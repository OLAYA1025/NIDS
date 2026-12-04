"""Motor del generador: simula la red del laboratorio y escribe los ficheros.

Todo sale de un único `random.Random` sembrado, incluidos los UUID, así que la
misma semilla y el mismo intervalo dan ficheros idénticos byte a byte.

Las líneas se crean en una cola ordenada por su hora (`ts`, o `last_ts` en el
tráfico, que es cuando nfstream emite el flujo) y se escriben en ese orden al
"vaciar" la cola hasta una hora dada. Los flujos marcados como ataque pasan,
al escribirse, por el `AlertAggregator` real: las alertas agregadas no son
plantillas, salen del mismo código que usa `nids.live`.
"""

from __future__ import annotations

import heapq
import json
import math
import os
import random
import uuid
from datetime import datetime
from pathlib import Path

from nids.aggregate import AlertAggregator
from nids.contract import FILES
from nids.fakedata import catalog as c
from nids.timefmt import ts_iso

TCP, UDP, ICMP = 6, 17, 1
CHUNK_MS = 120_000  # nfstream corta los flujos largos cada 120 s (ACTIVE_TIMEOUT_S)
MIN = 60_000
HOUR = 3_600_000
DAY = 24 * HOUR
_Z90 = 1.2816  # cuantil 0,9 de la normal estándar

_BYTES_MU = math.log(c.FLOW_BYTES_MEDIAN)
_BYTES_SIGMA = (math.log(c.FLOW_BYTES_P90) - _BYTES_MU) / _Z90
_DUR_MU = math.log(c.FLOW_DURATION_MS_MEDIAN)
_DUR_SIGMA = (math.log(c.FLOW_DURATION_MS_P90) - _DUR_MU) / _Z90

_DOMAIN = {d.name: d for d in c.DOMAINS}
_KIND_CHOICES = {
    kind: ([_DOMAIN[n] for n in names], [_DOMAIN[n].weight for n in names])
    for kind, names in c.KIND_DOMAINS.items()
}
_DEVICE = {d.name: d for d in c.DEVICES}
_GATEWAY = c.FakeDevice("router", None, c.GATEWAY_MAC, c.GATEWAY_IP, "router")


class Out:
    """Los seis ficheros del contrato abiertos para escribir, con su cuenta de líneas.

    `append=False` los trunca. Un fichero creado aquí queda con permisos 0o644.
    """

    def __init__(self, out_dir: Path, append: bool):
        out_dir.mkdir(parents=True, exist_ok=True)
        self.counts = {name: 0 for name in FILES.values()}
        self._files = {}
        for name in FILES.values():
            path = out_dir / name
            created = not path.exists()
            self._files[name] = path.open("a" if append else "w", encoding="utf-8")
            if created or not append:
                os.chmod(path, 0o644)

    def write(self, name: str, record: dict) -> None:
        self._files[name].write(json.dumps(record, ensure_ascii=False) + "\n")
        self.counts[name] += 1

    def flush(self) -> None:
        for f in self._files.values():
            f.flush()

    def close(self) -> None:
        for f in self._files.values():
            f.close()


class Engine:
    """Estado de la simulación: cola de líneas, cachés DNS y agregador."""

    def __init__(self, rng: random.Random, out: Out, scale: float = 1.0, stretch: float = 1.0):
        self.rng = rng
        self.out = out
        self.scale = scale
        self.stretch = stretch  # factor de tiempo de los ataques (stream lo comprime)
        self._heap: list[tuple[int, int, str, dict]] = []
        self._seq = 0
        # Cachés DNS como (creada, caduca) en ms. Los sucesos del plan se
        # simulan antes que el fondo de la misma hora, así que una entrada
        # solo vale en [creada, caduca): nunca se responde "desde el futuro".
        self._dev_cache: dict[tuple[str, str], tuple[int, int]] = {}  # (ip, dominio)
        self._dnsmasq_cache: dict[str, tuple[int, int]] = {}  # dominio
        self.agg = AlertAggregator(id_factory=self.uuid)

    # --- utilidades -------------------------------------------------------
    def uuid(self) -> str:
        return str(uuid.UUID(int=self.rng.getrandbits(128), version=4))

    def push(self, key_ms: int, name: str, record: dict) -> None:
        heapq.heappush(self._heap, (key_ms, self._seq, name, record))
        self._seq += 1

    def flush(self, until_ms: float) -> None:
        """Escribe, en orden, las líneas con hora < `until_ms`."""
        heap = self._heap
        while heap and heap[0][0] < until_ms:
            _, _, name, rec = heapq.heappop(heap)
            if name == FILES["flow_alerts"]:
                fired, alert_id = self.agg.add_linked(rec)
                if alert_id is not None:
                    rec = {**rec, "alert_id": alert_id}
                self.out.write(name, rec)
                for alert in fired:
                    self.out.write(FILES["alerts"], alert)
            else:
                self.out.write(name, rec)

    def discard_pending(self) -> None:
        self._heap.clear()

    def _eph(self) -> int:
        return self.rng.randint(32768, 60999)

    def _u(self, lo_hi: tuple[float, float]) -> float:
        return self.rng.uniform(*lo_hi)

    # --- registros --------------------------------------------------------
    def flow(self, t0: int, dur: int, src: c.FakeDevice, sport: int, dst_ip: str, dst_mac: str,
             dport: int, proto: int, up: tuple[int, int], down: tuple[int, int],
             in_scope: bool = True, expiration: str = "inactividad") -> dict:
        """Crea una línea de tráfico (bytes, paquetes por sentido) y la encola."""
        rec = {
            "flow_id": self.uuid(),
            "first_ts": ts_iso(t0),
            "last_ts": ts_iso(t0 + dur),
            "src_ip": src.ip, "src_port": sport, "src_mac": src.mac,
            "dst_ip": dst_ip, "dst_port": dport, "dst_mac": dst_mac,
            "protocol": proto, "ip_version": 4,
            "src2dst_bytes": up[0], "dst2src_bytes": down[0],
            "src2dst_packets": up[1], "dst2src_packets": down[1],
            "in_scope": in_scope, "expiration": expiration,
        }
        self.push(t0 + dur, FILES["traffic"], rec)
        return rec

    def mark(self, flow: dict, label: str, confidence: float, lowconf: bool = False) -> None:
        """Encola la alerta por flujo de `flow` (o su línea de baja confianza)."""
        rec = {
            "flow_id": flow["flow_id"], "ts": flow["last_ts"],
            "src_ip": flow["src_ip"], "src_port": flow["src_port"],
            "dst_ip": flow["dst_ip"], "dst_port": flow["dst_port"],
            "protocol": flow["protocol"], "label": label,
            "confidence": round(confidence, 4),
        }
        name = FILES["lowconf"] if lowconf else FILES["flow_alerts"]
        key = round(_ms(flow["last_ts"]))
        self.push(key, name, rec)

    def lease(self, t: int, event: str, dev: c.FakeDevice, expires: int | None) -> None:
        self.push(t, FILES["leases"], {
            "ts": ts_iso(t), "event": event, "mac": dev.mac, "ip": dev.ip,
            "hostname": dev.hostname, "expires": None if expires is None else ts_iso(expires),
        })

    # --- tráfico normal ---------------------------------------------------
    def resolve(self, dev: c.FakeDevice, t: int, domain: c.FakeDomain) -> int | None:
        """Consulta DNS si la caché del dispositivo caducó; devuelve la hora a la
        que puede conectar (o None si el nombre no existe)."""
        rng = self.rng
        key = (dev.ip, domain.name)
        if domain.ips and _valid(self._dev_cache.get(key), t):
            return t
        cached = _valid(self._dnsmasq_cache.get(domain.name), t)
        if not cached:
            self._dnsmasq_cache[domain.name] = (t, t + c.DNSMASQ_TTL_S * 1000)
        rtt = rng.randint(1, 4) if cached else rng.randint(15, 80)
        sport = self._eph()
        answers = list(domain.ips)
        self.push(t, FILES["dns"], {
            "ts": ts_iso(t), "client_ip": dev.ip, "qname": domain.name, "qtype": "A",
            "answers": answers, "cached": cached,
            "result": "respuesta" if answers else "nxdomain",
        })
        n_q = 1
        if dev.kind in ("movil", "tablet", "portatil") and rng.random() < 0.5:
            # La red es solo IPv4: la consulta AAAA no trae direcciones.
            self.push(t + 1, FILES["dns"], {
                "ts": ts_iso(t + 1), "client_ip": dev.ip, "qname": domain.name,
                "qtype": "AAAA", "answers": [], "cached": cached,
                "result": "nodata" if answers else "nxdomain",
            })
            n_q = 2
        q_len = 29 + len(domain.name)
        self.flow(t, rtt, dev, sport, c.GATEWAY_IP, c.GATEWAY_MAC, 53, UDP,
                  (n_q * q_len, n_q), (n_q * q_len + 16 * max(1, len(answers)), n_q))
        if not answers:
            return None
        self._dev_cache[key] = (t, t + rng.randint(*c.DEVICE_DNS_TTL_S) * 1000)
        return t + rtt + rng.randint(1, 20)

    def _sizes(self, cap_dur_ms: int = CHUNK_MS - 100) -> tuple[int, tuple[int, int], tuple[int, int]]:
        """(duración, (bytes, paquetes) subida, bajada) según la calibración."""
        rng = self.rng
        total = int(min(5e7, max(120, rng.lognormvariate(_BYTES_MU, _BYTES_SIGMA))))
        dur = int(min(cap_dur_ms, rng.lognormvariate(_DUR_MU, _DUR_SIGMA)))
        up_share = 0.5 if total < 1500 else rng.uniform(0.03, 0.2)
        pkt = min(1200.0, 90 + 0.02 * total)
        packets = max(2, round(total / pkt))
        up_b = max(60, int(total * up_share))
        up_p = max(1, round(packets * (0.5 if total < 1500 else 0.35)))
        return dur, (up_b, up_p), (max(0, total - up_b), max(1, packets - up_p))

    def connection(self, dev: c.FakeDevice, t: int, domain: c.FakeDomain | None = None,
                   max_dur_ms: int = CHUNK_MS - 100) -> dict | None:
        """Una conexión de `dev` a un dominio (con su DNS antes, si hace falta)."""
        rng = self.rng
        if domain is None:
            domains, weights = _KIND_CHOICES[dev.kind]
            domain = rng.choices(domains, weights)[0]
        start = self.resolve(dev, t, domain)
        if start is None:
            return None
        proto, port = c.SERVICE.get(domain.name, (TCP, 443))
        if domain.name in c.QUIC and rng.random() < c.QUIC_SHARE:
            proto = UDP
        dur, up, down = self._sizes(max_dur_ms)
        if proto == UDP and port == 123:
            dur, up, down = rng.randint(10, 60), (76, 1), (76, 1)
        return self.flow(start, dur, dev, self._eph(), rng.choice(domain.ips), c.GATEWAY_MAC,
                         port, proto, up, down)

    def event(self, dev: c.FakeDevice, t: int) -> None:
        """Un flujo de fondo de `dev`: casi siempre a un dominio; a veces local."""
        rng = self.rng
        r = rng.random()
        if r < c.MULTICAST_SHARE:
            m = rng.choice(c.MULTICAST)
            size = rng.randint(60, 400)
            self.flow(t, 0, dev, m.port, m.ip, m.mac, m.port, m.protocol, (size, 1), (0, 0),
                      in_scope=False)
        elif r < c.MULTICAST_SHARE + c.ICMP_SHARE:
            self.flow(t, rng.randint(1, 30), dev, 0, c.GATEWAY_IP, c.GATEWAY_MAC, 0, ICMP,
                      (98, 1), (98, 1))
        elif dev.kind == "movil" and r < c.MULTICAST_SHARE + c.ICMP_SHARE + c.LAN_SHARE:
            tv = _DEVICE["tele"]
            dur, up, down = self._sizes(20_000)
            self.flow(t, dur, dev, self._eph(), tv.ip, tv.mac, 3001, TCP, up, down)
        else:
            self.connection(dev, t)

    def background(self, dev: c.FakeDevice, a: int, b: int) -> None:
        """Flujos de fondo de `dev` en [a, b), proceso de Poisson con el ritmo de la hora."""
        rate = c.BASE_FPM[dev.kind] * self.scale * rhythm(dev.kind, a) / MIN  # por ms
        if rate <= 0:
            return
        t = a + self.rng.expovariate(rate)
        while t < b:
            self.event(dev, int(t))
            t += self.rng.expovariate(rate)

    def long_flow(self, dev: c.FakeDevice, t: int, domain: c.FakeDomain, total_bytes: int,
                  rate_bps: float) -> None:
        """Descarga o vídeo: un flujo largo que nfstream corta cada 120 s."""
        start = self.resolve(dev, t, domain)
        if start is None:
            return
        ip, sport = self.rng.choice(domain.ips), self._eph()
        left, t0 = total_bytes, start
        while left > 0:
            chunk = min(left, int(rate_bps * CHUNK_MS / 1000))
            dur = CHUNK_MS if chunk < left else max(1000, int(chunk / rate_bps * 1000))
            down_p = max(1, chunk // 1400)
            self.flow(t0, dur, dev, sport, ip, c.GATEWAY_MAC, 443, TCP,
                      (down_p // 2 * 66, down_p // 2), (chunk, down_p),
                      expiration="corte" if chunk < left else "inactividad")
            left -= chunk
            t0 += dur

    # --- ataques ----------------------------------------------------------
    def portscan(self, t: int, atk: c.FakeDevice, victim: c.FakeDevice, n: int) -> None:
        rng = self.rng
        span = self._u(c.PORTSCAN_SPAN_S) * 1000 * self.stretch
        ports = rng.sample(range(1, 1025), n) if n <= 1024 else rng.sample(range(1, 65536), n)
        sport = rng.randint(40000, 60000)  # nmap usa un único puerto de origen
        for i, offs in enumerate(sorted(rng.random() * span for _ in range(n))):
            f = self.flow(t + int(offs), rng.randint(0, 1), atk, sport, victim.ip, victim.mac,
                          ports[i], TCP, (58, 1), (54, 1))
            self.mark(f, "PortScan", rng.uniform(0.97, 1.0))

    def dos(self, t: int, atk: c.FakeDevice, victim: c.FakeDevice, n: int, port: int = 8080) -> None:
        rng = self.rng
        span = self._u(c.DOS_SPAN_S) * 1000 * self.stretch
        for offs in sorted(rng.random() * span for _ in range(n)):
            f = self.flow(t + int(offs), rng.randint(0, 3), atk, self._eph(), victim.ip,
                          victim.mac, port, TCP, (138, 1), (138, 1))
            if rng.random() < 0.95:  # el resto el modelo no lo marca
                self.mark(f, "DoS", rng.uniform(0.9, 1.0))

    def ddos(self, t: int, atks: list[c.FakeDevice], victim: c.FakeDevice, minutes: float,
             port: int = 80) -> None:
        """Varios orígenes contra un destino, cada uno por debajo del umbral de origen."""
        rng = self.rng
        end = t + minutes * MIN * self.stretch
        for atk in atks:
            gap = MIN * self.stretch / self._u(c.DDOS_FLOWS_PER_MIN)
            tt = t + rng.random() * gap
            while tt < end:
                b = rng.randint(330, 480)
                f = self.flow(int(tt), rng.randint(1, 40), atk, self._eph(), victim.ip,
                              victim.mac, port, TCP, (b - 120, 3), (120, 2))
                self.mark(f, "DDoS", rng.uniform(0.85, 1.0))
                tt += gap * rng.uniform(0.85, 1.15)

    def bruteforce(self, t: int, atk: c.FakeDevice, n: int, lowconf_share: float = c.FB_LOWCONF_SHARE) -> None:
        """hydra contra el SSH del PC (puerto 22 de la puerta de enlace)."""
        rng = self.rng
        gap = MIN * self.stretch / self._u(c.FB_FLOWS_PER_MIN)
        low = set(rng.sample(range(n), round(n * lowconf_share)))
        tt = float(t)
        for i in range(n):
            dur = int(rng.uniform(15_000, 20_000) * self.stretch)
            b = rng.randint(6300, 6800)
            f = self.flow(int(tt), dur, atk, self._eph(), c.GATEWAY_IP, c.GATEWAY_MAC, 22, TCP,
                          (b * 45 // 100, 21), (b - b * 45 // 100, 21))
            if i in low:
                self.mark(f, "FuerzaBruta", rng.uniform(0.4, 0.79), lowconf=True)
            else:
                self.mark(f, "FuerzaBruta", rng.uniform(0.95, 1.0))
            tt += gap * rng.uniform(0.9, 1.1)

    def false_alarm(self, t: int, dev: c.FakeDevice, n: int) -> None:
        """Navegación normal de un móvil que el modelo marca como PortScan."""
        rng = self.rng
        span = rng.uniform(30_000, 50_000)
        for offs in sorted(rng.random() * span for _ in range(n)):
            f = self.connection(dev, t + int(offs), max_dur_ms=3000)
            if f is not None:
                self.mark(f, "PortScan", rng.uniform(0.80, 0.93))

    def phone_lowconf(self, t: int, dev: c.FakeDevice) -> None:
        f = self.connection(dev, t, _DOMAIN["www.instagram.com"])
        if f is not None:
            self.mark(f, self.rng.choice(("DoS", "DDoS")), self.rng.uniform(0.4, 0.79), lowconf=True)

    def attack(self, kind: str, t: int, size: float | None = None) -> None:
        """Lanza un ataque de la clase `kind` con atacantes y víctimas al azar.

        `size`: flujos (PortScan, DoS, FuerzaBruta) o minutos (DDoS); None usa
        los rangos calibrados.
        """
        rng = self.rng
        atk = rng.choice(c.ATTACKERS)
        if kind == "PortScan":
            victim = rng.choice([_GATEWAY, _DEVICE["portatil"], _DEVICE["camara"], _DEVICE["tele"]])
            self.portscan(t, atk, victim, int(size or rng.randint(*c.PORTSCAN_FLOWS)))
        elif kind == "DoS":
            self.dos(t, atk, _DEVICE["portatil"], int(size or rng.randint(*c.DOS_FLOWS)))
        elif kind == "DDoS":
            atks = rng.sample(c.ATTACKERS, rng.randint(3, len(c.ATTACKERS)))
            self.ddos(t, atks, _DEVICE["camara"], size or self._u(c.DDOS_MINUTES))
        elif kind == "FuerzaBruta":
            n = int(size or round(self._u(c.FB_MINUTES) * self._u(c.FB_FLOWS_PER_MIN)))
            self.bruteforce(t, atk, n)
        else:
            raise ValueError(f"clase de ataque desconocida: {kind!r}")


def rhythm(kind: str, t_ms: int) -> float:
    """Multiplicador de actividad de la hora local (Colombia) de `t_ms`."""
    if kind in c.FLAT_KINDS:
        return 1.0
    hour = int((t_ms // HOUR + c.UTC_OFFSET_H) % 24)
    return c.RHYTHM[hour]


def local_hour(t_ms: int) -> int:
    return int((t_ms // HOUR + c.UTC_OFFSET_H) % 24)


def _ms(ts: str) -> float:
    return datetime.fromisoformat(ts).timestamp() * 1000


def _valid(entry: tuple[int, int] | None, t: int) -> bool:
    """¿La entrada de caché `(creada, caduca)` responde en el instante `t`?"""
    return entry is not None and entry[0] <= t < entry[1]
