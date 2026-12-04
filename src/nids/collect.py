"""Colector de DNS y concesiones DHCP: registro de dnsmasq -> `dns.jsonl` y `leases.jsonl`.

`dnsmasq` (configurado por `scripts/net-up.sh` con `log-queries=extra` y
`log-facility=/run/nids/dnsmasq.log`) escribe una línea por consulta y otra por
cada respuesta. Este módulo:

- sigue ese registro como `tail -F` (espera a que exista, aguanta truncados y
  sustituciones del fichero y no procesa una línea hasta que tiene su `\\n`);
- junta las líneas de una misma consulta por su número de serie y escribe una
  línea de `dns.jsonl` cuando la consulta lleva un rato sin líneas nuevas;
- relee cada pocos segundos el fichero de concesiones de dnsmasq y escribe en
  `leases.jsonl` las altas, renovaciones y bajas.

En uso real `/run/nids` solo lo lee root, así que se ejecuta con `sudo`:

    sudo .venv/bin/python -m nids.collect --out-dir data/live
"""

from __future__ import annotations

import argparse
import ipaddress
import logging
import os
import re
import signal
import sys
import threading
import time
from collections import OrderedDict
from collections.abc import Callable
from dataclasses import dataclass, field
from datetime import datetime, timedelta
from pathlib import Path

from jsonschema import ValidationError

from nids.alerts import AlertWriter
from nids.contract import FILES, validate_record
from nids.timefmt import ts_iso

log = logging.getLogger(__name__)

DEFAULT_DNS_LOG = "/run/nids/dnsmasq.log"
DEFAULT_LEASES = "/run/nids/dnsmasq.leases"

# Meses de `ctime()`: siempre en inglés, no dependen del locale.
_MONTHS = {m: i for i, m in enumerate(
    "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split(), start=1)}

# Cabecera que pone dnsmasq a cada línea cuando escribe en fichero (log.c):
# `ctime()+4` recortado a 15 caracteres ("Dec  3 18:20:05", día con espacio) y
# "dnsmasq[PID]: ". Las líneas de DHCP llevan "dnsmasq-dhcp[PID]: ".
_HEADER = re.compile(
    r"^(?P<mon>[A-Z][a-z]{2}) +(?P<day>\d{1,2}) (?P<hms>\d{2}:\d{2}:\d{2}) "
    r"dnsmasq(?P<func>-[a-z]+)?\[\d+\]: (?P<msg>.*)$")
# Mensaje de `log_query()` con log-queries=extra: "SERIAL IP/PUERTO ...".
_QUERY = re.compile(
    r"^(?P<serial>\d+) (?P<ip>[0-9A-Fa-f:.]+)/\d+ query\[(?P<qtype>[^\]]+)\] (?P<name>\S+)"
    r" from \S+$")
_ANSWER = re.compile(
    r"^(?P<serial>\d+) (?P<ip>[0-9A-Fa-f:.]+)/\d+"
    r" (?P<kind>reply|cached|cached-stale|config|DHCP|auth|/\S+)"
    r" (?P<name>\S+) is (?P<value>.+)$")
# Sufijos que añade log-queries=extra al final de la línea, tras el valor.
_EXTRA = re.compile(r" \((?:DNSSEC signed|EDE: [^)]*)\)$")

_RESULT_CODES = {"NXDOMAIN": "nxdomain"}


@dataclass(frozen=True)
class DnsEvent:
    """Una línea de consulta o respuesta de dnsmasq ya interpretada.

    `kind`: `query`, `reply`, `cached`, `config` o `forwarded`. `qtype` solo
    lo tienen las consultas; `value` solo las respuestas (una IP, `NXDOMAIN`,
    `NODATA...`, `<CNAME>`, ...).
    """

    ts: str
    serial: int
    client_ip: str
    kind: str
    qname: str
    qtype: str | None
    value: str | None


def _is_ip(text: str) -> bool:
    try:
        ipaddress.ip_address(text)
    except ValueError:
        return False
    return True


def _line_time(mon: str, day: int, hms: str, now: datetime) -> datetime | None:
    """Hora local del registro (sin año) -> datetime consciente en la zona de `now`.

    El año es el de `now`; si así queda más de un día por delante de `now`
    (una línea del 31 de diciembre leída el 2 de enero), es del año anterior.
    """
    month = _MONTHS.get(mon)
    if month is None:
        return None
    hh, mm, ss = (int(x) for x in hms.split(":"))
    for year in (now.year, now.year - 1):
        try:
            dt = datetime(year, month, day, hh, mm, ss, tzinfo=now.tzinfo)
        except ValueError:  # día imposible (Dec 99, 29 de febrero en año no bisiesto)
            continue
        if dt - now <= timedelta(days=1):
            return dt
    return None


def parse_dnsmasq_line(line: str, now: datetime) -> DnsEvent | None:
    """Interpreta una línea del registro de dnsmasq; `None` si no es consulta ni respuesta.

    Formato confirmado en el código de dnsmasq (2.9x; `src/cache.c`,
    `log_query()`, y `src/log.c`, `my_syslog()`). Con `log-queries=extra` y
    `log-facility=FICHERO` cada línea es::

        MMM dd HH:MM:SS dnsmasq[PID]: SERIAL IP/PUERTO query[TIPO] NOMBRE from IP
        MMM dd HH:MM:SS dnsmasq[PID]: SERIAL IP/PUERTO reply|cached|config NOMBRE is VALOR

    - La cabecera es `ctime()+4` recortado a 15 caracteres (hora local, mes en
      inglés, día rellenado con espacio: `Dec  3`) seguido de `dnsmasq[PID]: `.
    - `SERIAL IP/PUERTO` es `log_display_id` y la dirección de origen de la
      consulta: el mismo número de serie une la consulta con sus respuestas.
    - `VALOR` es una IP, `NXDOMAIN`, `NODATA`, `NODATA-IPv4`, `NODATA-IPv6`,
      `<CNAME>`, `<TIPO>` para otros registros, o un código como `SERVFAIL`.
      La opción `extra` puede añadir ` (DNSSEC signed)` o ` (EDE: ...)`, que
      se quitan.
    - `cached-stale` (respuesta caducada servida desde la caché) se trata como
      `cached`.
    - Las respuestas locales cuyo origen es `DHCP` (nombre de una concesión),
      la ruta de un fichero hosts (`/etc/hosts`) o `auth` (zona autoritativa)
      se tratan como `config` (`cached=True`).

    Se ignoran (devuelven `None`) `forwarded`, `dnssec-query`, `validation`,
    las líneas de arranque, las de `dnsmasq-dhcp` y cualquier otra cosa.
    """
    m = _HEADER.match(line.rstrip("\r\n"))
    if m is None or m["func"]:
        return None
    msg = m["msg"]
    q = _QUERY.match(msg)
    a = None if q else _ANSWER.match(msg)
    hit = q or a
    if hit is None or not _is_ip(hit["ip"]):
        return None
    dt = _line_time(m["mon"], int(m["day"]), m["hms"], now)
    if dt is None:
        return None
    ts = ts_iso(dt.timestamp() * 1000)
    if q:
        return DnsEvent(ts=ts, serial=int(q["serial"]), client_ip=q["ip"], kind="query",
                        qname=q["name"], qtype=q["qtype"], value=None)
    kind = a["kind"]
    if kind == "cached-stale":
        kind = "cached"
    elif kind in ("DHCP", "auth") or kind.startswith("/"):
        kind = "config"
    value = _EXTRA.sub("", a["value"])
    return DnsEvent(ts=ts, serial=int(a["serial"]), client_ip=a["ip"], kind=kind,
                    qname=a["name"], qtype=None, value=value)


@dataclass
class _Pending:
    ev: DnsEvent
    last_ms: int
    answers: list[str] = field(default_factory=list)
    cached: bool = False
    code: str | None = None

    def record(self) -> dict:
        if self.answers:
            result = "respuesta"
        else:
            result = self.code or "sin_respuesta"
        return {
            "ts": self.ev.ts,
            "client_ip": self.ev.client_ip,
            "qname": self.ev.qname,
            "qtype": self.ev.qtype,
            "answers": list(self.answers),
            "cached": self.cached,
            "result": result,
        }


class DnsAssembler:
    """Junta la consulta y sus respuestas (mismo `serial`) en un registro `dns`.

    Una consulta se emite cuando lleva `quiet_ms` sin líneas nuevas de su
    serie. Como mucho hay `max_pending` consultas abiertas; si se pasa, se
    emiten las que llevan más tiempo sin actividad. Una consulta nueva con un
    serial que ya estaba abierto (dnsmasq reiniciado) cierra la anterior.
    """

    def __init__(self, quiet_ms: int = 2000, max_pending: int = 10000):
        self.quiet_ms = quiet_ms
        self.max_pending = max_pending
        # Ordenado por última actividad: lo más antiguo, al principio.
        self._pending: OrderedDict[int, _Pending] = OrderedDict()

    def feed(self, ev: DnsEvent, now_ms: int) -> list[dict]:
        out: list[dict] = []
        if ev.kind == "query":
            old = self._pending.pop(ev.serial, None)
            if old is not None:
                out.append(old.record())
            self._pending[ev.serial] = _Pending(ev=ev, last_ms=now_ms)
            while len(self._pending) > self.max_pending:
                out.append(self._pending.popitem(last=False)[1].record())
        else:
            p = self._pending.get(ev.serial)
            if p is None:  # respuesta de una consulta que no vimos
                return out + self.flush(now_ms)
            p.last_ms = now_ms
            self._pending.move_to_end(ev.serial)
            if ev.kind in ("cached", "config"):
                p.cached = True
            value = ev.value or ""
            if _is_ip(value):
                if value not in p.answers:
                    p.answers.append(value)
            elif value in _RESULT_CODES:
                p.code = _RESULT_CODES[value]
            elif value.startswith("NODATA"):
                p.code = "nodata"
            # <CNAME>, <TIPO>, SERVFAIL, ...: no son IPs, no cuentan (R4).
        return out + self.flush(now_ms)

    def flush(self, now_ms: int, force: bool = False) -> list[dict]:
        out = []
        while self._pending:
            serial, p = next(iter(self._pending.items()))
            if not force and now_ms - p.last_ms < self.quiet_ms:
                break
            del self._pending[serial]
            out.append(p.record())
        return out


@dataclass(frozen=True)
class Lease:
    """Concesión DHCP: MAC en minúsculas, IP, hostname y expiración (ISO UTC)."""

    mac: str
    ip: str
    hostname: str | None
    expires: str | None


_MAC = re.compile(r"^([0-9a-f]{2}:){5}[0-9a-f]{2}$")


def parse_leases(text: str) -> dict[str, Lease]:
    """Fichero de concesiones de dnsmasq -> `{mac: Lease}`.

    Cada línea es `EXPIRA MAC IP HOST CLIENTID` (`EXPIRA` en segundos desde
    epoch, `0` si no expira; `HOST` es `*` si el dispositivo no dio nombre).
    La línea `duid` y las concesiones IPv6 que la siguen (con IAID en lugar de
    MAC) se ignoran, igual que las líneas mal formadas.
    """
    leases: dict[str, Lease] = {}
    for line in text.splitlines():
        parts = line.split()
        if len(parts) < 4 or parts[0] == "duid":
            continue
        expiry, mac, ip, host = parts[0], parts[1].lower(), parts[2], parts[3]
        if not expiry.isdigit() or not _MAC.match(mac) or not _is_ip(ip):
            continue
        seconds = int(expiry)
        leases[mac] = Lease(
            mac=mac,
            ip=ip,
            hostname=None if host == "*" else host,
            expires=None if seconds == 0 else ts_iso(seconds * 1000),
        )
    return leases


def _lease_record(event: str, lease: Lease, ts: str) -> dict:
    return {"ts": ts, "event": event, "mac": lease.mac, "ip": lease.ip,
            "hostname": lease.hostname, "expires": lease.expires}


def diff_leases(prev: dict[str, Lease], cur: dict[str, Lease], ts: str) -> list[dict]:
    """Cambios entre dos lecturas: `alta`, `renovacion` (cambia ip, hostname o
    expires) y `baja` (con los últimos datos conocidos), ordenados por MAC."""
    out = []
    for mac in sorted(prev.keys() | cur.keys()):
        old, new = prev.get(mac), cur.get(mac)
        if old is None:
            out.append(_lease_record("alta", new, ts))
        elif new is None:
            out.append(_lease_record("baja", old, ts))
        elif new != old:
            out.append(_lease_record("renovacion", new, ts))
    return out


class _Tail:
    """Sigue un fichero de texto como `tail -F`, por líneas completas.

    - Si no existe, espera (cada `read()` lo vuelve a intentar).
    - Si el tamaño baja de lo ya leído (truncado) o cambia el inodo
      (sustituido), vuelve a abrir desde el principio. Antes de cambiar de
      inodo termina de leer el fichero viejo, así no se pierde su final.
    - Una última línea sin `\\n` se guarda hasta que se complete.
    """

    def __init__(self, path: str, from_start: bool):
        self.path = path
        self._f = None
        self._ino: int | None = None
        self._buf = b""
        self._open(from_start=from_start)

    def _open(self, from_start: bool) -> None:
        try:
            f = open(self.path, "rb")
        except FileNotFoundError:
            return
        if not from_start:
            f.seek(0, os.SEEK_END)
        self._f = f
        self._ino = os.fstat(f.fileno()).st_ino
        self._buf = b""

    def _drain(self) -> list[str]:
        data = self._f.read()
        if not data:
            return []
        chunks = (self._buf + data).split(b"\n")
        self._buf = chunks.pop()
        return [c.decode("utf-8", errors="replace") for c in chunks]

    def read(self) -> list[str]:
        """Líneas completas nuevas (sin `\\n`)."""
        if self._f is None:
            self._open(from_start=True)  # un fichero que aparece se lee entero
            if self._f is None:
                return []
        try:
            st = os.stat(self.path)
        except FileNotFoundError:
            return self._drain()  # rotado y aún sin sustituto: lo que quede del viejo
        if st.st_ino != self._ino:
            lines = self._drain()
            self.close()
            self._open(from_start=True)
            return lines + (self._drain() if self._f else [])
        if st.st_size < self._f.tell():
            self._f.seek(0)
            self._buf = b""
        return self._drain()

    def close(self) -> None:
        if self._f is not None:
            self._f.close()
            self._f = None


def _read_leases(path: str) -> dict[str, Lease] | None:
    """Concesiones vigentes, o `None` si el fichero no se puede leer ahora."""
    try:
        return parse_leases(Path(path).read_text(encoding="utf-8", errors="replace"))
    except OSError:
        return None


def _local_now() -> datetime:
    return datetime.now().astimezone()


def run_collect(
    out_dir: str,
    dns_log: str,
    leases: str,
    *,
    poll_s: float = 1.0,
    leases_every_s: float = 5.0,
    from_start: bool = False,
    stop: threading.Event | None = None,
    max_loops: int | None = None,
    now: Callable[[], datetime] = _local_now,
) -> dict:
    """Bucle del colector; devuelve `{"dns", "leases", "bad_lines"}` (líneas escritas
    y líneas descartadas).

    Al arrancar emite un `alta` por cada concesión vigente. Después, en cada
    vuelta: lee las líneas nuevas del registro de dnsmasq (desde el final, o
    desde el principio con `from_start`), las junta en consultas, escribe las
    que ya están cerradas y, cada `leases_every_s`, compara las concesiones con
    la lectura anterior. Termina cuando se activa `stop` o tras `max_loops`
    vueltas, y entonces escribe también las consultas abiertas.

    `now()` da la hora local consciente: se llama una vez al arrancar y una al
    principio de cada vuelta. Si no se puede leer el fichero de concesiones,
    se mantiene la lectura anterior (no se inventan bajas).

    `bad_lines` cuenta las líneas que no son de dnsmasq y los registros que no
    cumplen el contrato (no se escriben). Las líneas de dnsmasq que no son
    consultas ni respuestas (`forwarded`, DHCP, arranque) no cuentan.
    """
    out = Path(out_dir)
    stats = {"dns": 0, "leases": 0, "bad_lines": 0}
    dns_name, leases_name = FILES["dns"], FILES["leases"]
    dns_w = AlertWriter(str(out / dns_name), echo=False)
    lease_w = AlertWriter(str(out / leases_name), echo=False)
    tail = _Tail(dns_log, from_start=from_start)
    assembler = DnsAssembler()

    def emit(writer: AlertWriter, filename: str, key: str, records: list[dict]) -> None:
        for rec in records:
            try:
                validate_record(filename, rec)
            except ValidationError as exc:
                stats["bad_lines"] += 1
                log.warning("registro %s descartado: %s", filename, exc.message)
                continue
            writer.write(rec)
            stats[key] += 1

    def now_ms(dt: datetime) -> int:
        return int(dt.timestamp() * 1000)

    try:
        t = now()
        prev = _read_leases(leases) or {}
        emit(lease_w, leases_name, "leases", diff_leases({}, prev, ts_iso(now_ms(t))))
        last_leases = time.monotonic()
        loops = 0
        while not (stop is not None and stop.is_set()):
            if max_loops is not None and loops >= max_loops:
                break
            loops += 1
            t = now()
            ms = now_ms(t)
            for line in tail.read():
                ev = parse_dnsmasq_line(line, t)
                if ev is None:
                    if line.strip() and not _HEADER.match(line):
                        stats["bad_lines"] += 1
                    continue
                emit(dns_w, dns_name, "dns", assembler.feed(ev, ms))
            emit(dns_w, dns_name, "dns", assembler.flush(ms))
            if time.monotonic() - last_leases >= leases_every_s:
                last_leases = time.monotonic()
                cur = _read_leases(leases)
                if cur is not None:
                    emit(lease_w, leases_name, "leases", diff_leases(prev, cur, ts_iso(ms)))
                    prev = cur
            if poll_s > 0:
                if stop is not None:
                    stop.wait(poll_s)
                else:
                    time.sleep(poll_s)
    finally:
        emit(dns_w, dns_name, "dns", assembler.flush(0, force=True))
        tail.close()
        dns_w.close()
        lease_w.close()
    return stats


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="python -m nids.collect",
        description="Lee el registro DNS y las concesiones DHCP de dnsmasq y escribe "
                    "dns.jsonl y leases.jsonl en --out-dir.")
    parser.add_argument("--out-dir", required=True, help="carpeta de salida (JSONL del contrato)")
    parser.add_argument("--dns-log", default=DEFAULT_DNS_LOG,
                        help=f"registro de dnsmasq (por defecto {DEFAULT_DNS_LOG})")
    parser.add_argument("--leases", default=DEFAULT_LEASES,
                        help=f"concesiones de dnsmasq (por defecto {DEFAULT_LEASES})")
    parser.add_argument("--from-start", action="store_true",
                        help="leer el registro desde el principio en vez de desde el final")
    args = parser.parse_args(argv)
    logging.basicConfig(level=logging.INFO, format="%(levelname)s %(message)s")

    stop = threading.Event()
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda *_: stop.set())
    print(f"Colector: {args.dns_log} y {args.leases} -> {args.out_dir} (Ctrl-C para parar)",
          file=sys.stderr)
    stats = run_collect(args.out_dir, args.dns_log, args.leases,
                        from_start=args.from_start, stop=stop)
    print(f"Fin: {stats['dns']} consultas DNS, {stats['leases']} cambios de concesión, "
          f"{stats['bad_lines']} líneas descartadas", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
