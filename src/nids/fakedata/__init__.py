"""Datos de prueba inventados con el formato del contrato v1.

Genera los seis ficheros del contrato (`alerts.jsonl`, `alerts.flows.jsonl`,
`alerts.lowconf.jsonl`, `traffic.flows.jsonl`, `dns.jsonl`, `leases.jsonl`)
para una red de laboratorio inventada: 8 dispositivos (uno se va y otro llega
a mitad del periodo), dominios de servicios conocidos, ritmo diario de
Colombia (valle de 01 a 07, pico de tarde, una descarga grande al día) y cada
día un PortScan, un DoS, un DDoS (contra un destino, desde 3 o más atacantes)
y dos FuerzaBruta contra el SSH del PC. Hay además 2 o 3 candidatas a falsa
alarma (un móvil que navega y el modelo marca como PortScan, justo por encima
del umbral) y algunas líneas de baja confianza.

Nada sale de capturas reales: dispositivos, MACs, IPs y dominios están en
`nids.fakedata.catalog`; de las grabaciones locales solo se tomaron números
agregados (ver ese módulo).

Uso:

    uv run python -m nids.fakedata --out-dir data/sample --days 7 --seed 1
    uv run python -m nids.fakedata --out-dir data/sample --live --speed 10
    uv run python -m nids.fakedata examples     # regenera contract/v1/examples/

Con `--live` y un `--speed` alto, cada DDoS da primero una alerta con
`role: "destino"` y después una con `role: "origen"` por cada atacante; con
`--speed 1` (y en los datos por lotes) solo sale la de `destino`.

Nunca escribe en `data/live/` (los datos reales del detector).
"""

from __future__ import annotations

import math
import random
import threading
import time
from datetime import UTC, datetime
from pathlib import Path

from nids.contract import CONTRACT_DIR
from nids.fakedata import catalog as c
from nids.fakedata.catalog import (
    ARRIVING,
    ATTACKERS,
    DEVICES,
    DOMAINS,
    FALSE_ALARM_DEVICE,
    GATEWAY_IP,
    GATEWAY_MAC,
    LEAVING,
    MULTICAST,
    FakeDevice,
    FakeDomain,
    FakeMulticast,
)
from nids.fakedata.engine import DAY, HOUR, MIN, Engine, Out, local_hour

__all__ = [
    "ATTACKERS",
    "DEVICES",
    "DOMAINS",
    "GATEWAY_IP",
    "GATEWAY_MAC",
    "LIVE_DIR",
    "MULTICAST",
    "FakeDevice",
    "FakeDomain",
    "FakeMulticast",
    "generate",
    "main",
    "stream",
    "write_examples",
]

REPO_DIR = CONTRACT_DIR.parent.parent
LIVE_DIR = REPO_DIR / "data" / "live"
EXAMPLES_DIR = CONTRACT_DIR / "examples"
EXAMPLES_SEED = 2026
EXAMPLES_END = datetime(2026, 12, 3, 23, 45, tzinfo=UTC)  # 18:45 en Colombia
ATTACK_EVERY_S = 240  # modo en directo: un ataque cada 4 min (a speed 1)
ATTACK_KINDS = ("PortScan", "DoS", "DDoS", "FuerzaBruta", "FuerzaBruta")
SLOT_MS = 20 * MIN  # los ataques de un día caen en franjas distintas de 20 min
_BY_NAME = {d.name: d for d in DEVICES}


def check_out_dir(out_dir: Path) -> Path:
    """Ruta resuelta de `out_dir`; `SystemExit` si es `data/live` o está dentro.

    Se comprueba contra el `data/live` del repositorio y contra el del
    directorio actual, para no mezclar nunca datos inventados con reales.
    """
    resolved = Path(out_dir).expanduser().resolve()
    for live in {LIVE_DIR.resolve(), (Path.cwd() / "data" / "live").resolve()}:
        if resolved == live or live in resolved.parents:
            raise SystemExit(
                f"nids.fakedata: no escribe en data/live ({resolved}): ahí van los datos "
                "reales del detector. Usa por ejemplo --out-dir data/sample."
            )
    return resolved


def _utc_ms(dt: datetime) -> int:
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=UTC)
    return int(dt.timestamp() * 1000)


def _now_ms() -> int:
    return int(time.time() * 1000)


def _presence(start: int, end: int, leave: int, arrive: int) -> dict[str, tuple[int, int]]:
    """Intervalo [desde, hasta) en que cada dispositivo está en la red."""
    out = {}
    for d in DEVICES:
        if d.name == LEAVING:
            out[d.name] = (start, leave)
        elif d.name == ARRIVING:
            out[d.name] = (arrive, end)
        else:
            out[d.name] = (start, end)
    return out


def _leases(eng: Engine, presence: dict[str, tuple[int, int]], end: int, renew_ms: int) -> None:
    """Alta al llegar, renovación cada `renew_ms` y baja si se va antes del final."""
    lease_ms = c.LEASE_TIME_S * 1000
    for d in DEVICES:
        p0, p1 = presence[d.name]
        eng.lease(p0, "alta", d, p0 + lease_ms)
        t = p0 + renew_ms
        last = p0
        while t < min(p1, end):
            eng.lease(t, "renovacion", d, t + lease_ms)
            last = t
            t += renew_ms
        if p1 < end:
            eng.lease(p1, "baja", d, last + lease_ms)


def _slots(a: int, b: int, hours: range | None) -> list[int]:
    """Inicios de franjas de 20 min en [a, b) cuya hora local está en `hours`."""
    first = -(-a // SLOT_MS) * SLOT_MS
    return [s for s in range(first, b, SLOT_MS) if hours is None or local_hour(s) in hours]


def _plan(rng: random.Random, start: int, end: int) -> list[tuple[int, str, str]]:
    """Calendario de sucesos: (hora, tipo, detalle), ordenado por hora."""
    plan: list[tuple[int, str, str]] = []
    last_ok = end - 30 * MIN
    for i in range(max(1, math.ceil((end - start) / DAY - 1e-9))):
        ws, we = start + i * DAY, min(start + (i + 1) * DAY, last_ok)
        if we <= ws:
            continue
        slots = _slots(ws, we, range(9, 23))
        if len(slots) < len(ATTACK_KINDS):
            slots = _slots(ws, we, None)
        kinds = list(ATTACK_KINDS)
        rng.shuffle(kinds)
        chosen = sorted(rng.sample(slots, min(len(kinds), len(slots))))
        for s, kind in zip(chosen, kinds):
            plan.append((s + rng.randint(0, 5 * MIN), "ataque", kind))
        for _ in range(rng.randint(*c.PHONE_LOWCONF_PER_DAY)):
            plan.append((rng.randint(ws, we - 1), "lowconf", FALSE_ALARM_DEVICE))
        day_slots = _slots(ws, we, range(10, 23)) or slots
        if day_slots:
            plan.append((rng.choice(day_slots) + rng.randint(0, 10 * MIN), "descarga", "portatil"))
        tv_slots = _slots(ws, we, range(19, 23)) or slots
        for s in rng.sample(tv_slots, min(len(tv_slots), rng.randint(1, 2))):
            plan.append((s + rng.randint(0, 10 * MIN), "video", "tele"))
    evening = _slots(start, last_ok, range(18, 23)) or _slots(start, last_ok, None)
    for s in rng.sample(evening, min(len(evening), rng.choice((2, 3)))):
        plan.append((s + rng.randint(0, 15 * MIN), "falsa", FALSE_ALARM_DEVICE))
    return sorted(plan)


def _run_plan_item(eng: Engine, t: int, what: str, detail: str) -> None:
    rng = eng.rng
    if what == "ataque":
        eng.attack(detail, t)
    elif what == "lowconf":
        eng.phone_lowconf(t, _BY_NAME[detail])
    elif what == "falsa":
        eng.false_alarm(t, _BY_NAME[detail], rng.randint(*c.FALSE_ALARM_FLOWS))
    elif what == "descarga":
        eng.long_flow(_BY_NAME[detail], t, _domain("dl.google.com"),
                      int(rng.uniform(1.5e9, 4e9)), rng.uniform(6e6, 12e6))
    elif what == "video":
        rate = rng.uniform(4e5, 9e5)
        name = rng.choice(("nflxvideo.net", "www.youtube.com"))
        eng.long_flow(_BY_NAME[detail], t, _domain(name), int(rate * rng.uniform(2400, 7200)),
                      rate)


def _domain(name: str) -> FakeDomain:
    return next(d for d in DOMAINS if d.name == name)


def _simulate(eng: Engine, start: int, end: int, plan, presence, renew_ms: int) -> None:
    """Recorre [start, end) por horas: sucesos, tráfico de fondo y escritura ordenada."""
    _leases(eng, presence, end, renew_ms)
    plan = list(plan)
    i = 0
    for h0 in range(start, end, HOUR):
        h1 = min(h0 + HOUR, end)
        while i < len(plan) and plan[i][0] < h1:
            _run_plan_item(eng, *plan[i])
            i += 1
        for d in DEVICES:
            p0, p1 = presence[d.name]
            a, b = max(h0, p0), min(h1, p1)
            if a < b:
                eng.background(d, a, b)
        eng.flush(h1)
    eng.discard_pending()  # lo que acabaría después de `end`


def generate(out_dir: Path, *, days: float = 7, seed: int = 1, end: datetime | None = None,
             scale: float = 1.0) -> dict[str, int]:
    """Escribe los seis ficheros de `days` días que acaban en `end` (por defecto,
    la hora actual en UTC redondeada a la hora). Trunca los que existan.

    Devuelve las líneas escritas en cada fichero. Misma `seed` y mismo `end`
    dan ficheros idénticos byte a byte.
    """
    out_dir = check_out_dir(out_dir)
    if days <= 0 or scale < 0:
        raise ValueError("days debe ser > 0 y scale >= 0")
    if end is None:
        end = datetime.now(UTC).replace(minute=0, second=0, microsecond=0)
    end_ms = _utc_ms(end)
    start_ms = end_ms - int(days * DAY)
    rng = random.Random(seed)
    out = Out(out_dir, append=False)
    try:
        eng = Engine(rng, out, scale=scale)
        mid = start_ms + (end_ms - start_ms) // 2
        presence = _presence(start_ms, end_ms, mid, mid + 10 * MIN)
        _simulate(eng, start_ms, end_ms, _plan(rng, start_ms, end_ms), presence,
                  c.LEASE_RENEW_S * 1000)
    finally:
        out.close()
    return dict(out.counts)


def write_examples(dir: Path) -> None:
    """Muestra pequeña (15 min) de cada fichero, con semilla y hora fijas.

    Es lo que se versiona en `contract/v1/examples/`. Los ataques van
    comprimidos en el tiempo para que quepan en pocas líneas.
    """
    out_dir = check_out_dir(dir)
    end = _utc_ms(EXAMPLES_END)
    start = end - 15 * MIN
    rng = random.Random(EXAMPLES_SEED)
    out = Out(out_dir, append=False)
    try:
        eng = Engine(rng, out, scale=0.03, stretch=0.2)
        presence = _presence(start, end, start + 8 * MIN, start + 9 * MIN)
        a = ATTACKERS
        cam, pc = _BY_NAME["camara"], _BY_NAME["portatil"]
        steps = [
            (start + 1 * MIN, lambda t: eng.portscan(t, a[0], pc, 21)),
            (start + 3 * MIN, lambda t: eng.ddos(t, list(a[1:4]), cam, 0.75)),
            (start + 6 * MIN, lambda t: eng.dos(t, a[0], pc, 23)),
            (start + 9 * MIN, lambda t: eng.bruteforce(t, a[2], 14)),
            (start + 11 * MIN, lambda t: eng.phone_lowconf(t, _BY_NAME[FALSE_ALARM_DEVICE])),
        ]
        _leases(eng, presence, end, 5 * MIN)
        for h0 in range(start, end, MIN):
            for t, step in steps:
                if h0 <= t < h0 + MIN:
                    step(t)
            for d in DEVICES:
                p0, p1 = presence[d.name]
                lo, hi = max(h0, p0), min(h0 + MIN, p1)
                if lo < hi:
                    eng.background(d, lo, hi)
            eng.flush(h0 + MIN)
        eng.discard_pending()
    finally:
        out.close()


def stream(out_dir: Path, *, seed: int = 1, speed: float = 1.0,
           stop: threading.Event | None = None, max_seconds: float | None = None) -> dict[str, int]:
    """Añade líneas con la hora actual hasta `stop` o `max_seconds`.

    El tráfico de fondo va al ritmo real (con el ritmo diario de la hora)
    multiplicado por `speed`, y cada `ATTACK_EVERY_S / speed` segundos empieza
    un ataque, comprimido en el tiempo por `speed`. Nunca escribe líneas con
    hora futura: lo pendiente al parar se descarta. Devuelve las líneas
    añadidas a cada fichero.
    """
    out_dir = check_out_dir(out_dir)
    if speed <= 0:
        raise ValueError("speed debe ser > 0")
    rng = random.Random(seed)
    out = Out(out_dir, append=True)
    stop = stop or threading.Event()
    try:
        eng = Engine(rng, out, scale=speed, stretch=1 / speed)
        devices = [d for d in DEVICES if d.name != LEAVING]
        t0 = last = _now_ms()
        lease_ms = c.LEASE_TIME_S * 1000
        renew_every = c.LEASE_RENEW_S * 1000 / speed
        for d in devices:
            eng.lease(t0, "alta", d, t0 + lease_ms)
        next_renew = t0 + renew_every
        every = ATTACK_EVERY_S * 1000 / speed
        next_attack, n_attack = float(t0), 0
        deadline = None if max_seconds is None else t0 + max_seconds * 1000
        while True:
            now = _now_ms()
            if now > last:
                for d in devices:
                    eng.background(d, last, now)
                last = now
            while next_attack <= now:
                kind = ATTACK_KINDS[n_attack % len(ATTACK_KINDS)]
                eng.attack(kind, int(next_attack))
                if n_attack % 3 == 2:
                    eng.false_alarm(int(next_attack), _BY_NAME[FALSE_ALARM_DEVICE],
                                    rng.randint(*c.FALSE_ALARM_FLOWS))
                n_attack += 1
                next_attack += every
            while next_renew <= now:
                for d in devices:
                    eng.lease(int(next_renew), "renovacion", d, int(next_renew) + lease_ms)
                next_renew += renew_every
            eng.flush(now + 1)
            out.flush()
            if stop.is_set() or (deadline is not None and now >= deadline):
                break
            wait = 0.2 if deadline is None else max(0.0, min(0.2, (deadline - now) / 1000))
            stop.wait(wait)
    finally:
        out.close()
    return dict(out.counts)


def main(argv: list[str] | None = None) -> int:
    from nids.fakedata.cli import main as _main

    return _main(argv)
