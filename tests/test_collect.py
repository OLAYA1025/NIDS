"""Tests del colector de DNS y concesiones DHCP.

Las líneas de dnsmasq y los ficheros de concesiones se escriben en el propio
test (datos inventados, subred de laboratorio). Nunca se lee `/run/nids`.
"""

import json
import os
import threading
from datetime import UTC, datetime, timedelta, timezone
from pathlib import Path

from nids.collect import (
    DnsAssembler,
    DnsEvent,
    Lease,
    diff_leases,
    parse_dnsmasq_line,
    parse_leases,
    run_collect,
)
from nids.contract import FILES, validate_file, validate_record

TZ = timezone(timedelta(hours=1))  # hora local fija para que el test no dependa del sistema
NOW = datetime(2026, 12, 3, 18, 30, 0, tzinfo=TZ)

Q1 = "Dec  3 18:20:05 dnsmasq[812]: 41 192.168.50.23/53211 query[A] example.com from 192.168.50.23"
F1 = "Dec  3 18:20:05 dnsmasq[812]: 41 192.168.50.23/53211 forwarded example.com to 1.1.1.1"
R1 = "Dec  3 18:20:05 dnsmasq[812]: 41 192.168.50.23/53211 reply example.com is 93.184.216.34"


def _ev(serial, kind, value=None, qname="example.com", qtype=None, client="192.168.50.23"):
    return DnsEvent(ts="2026-12-03T17:20:05.000Z", serial=serial, client_ip=client, kind=kind,
                    qname=qname, qtype=qtype, value=value)


def _q(serial, qname="example.com", qtype="A", client="192.168.50.23"):
    return _ev(serial, "query", qname=qname, qtype=qtype, client=client)


# --- parse_dnsmasq_line -------------------------------------------------------------------

def test_parse_query_and_reply_lines():
    q = parse_dnsmasq_line(Q1, NOW)
    assert q == DnsEvent(ts="2026-12-03T17:20:05.000Z", serial=41, client_ip="192.168.50.23",
                         kind="query", qname="example.com", qtype="A", value=None)
    r = parse_dnsmasq_line(R1, NOW)
    assert (r.kind, r.serial, r.qname, r.value, r.qtype) == (
        "reply", 41, "example.com", "93.184.216.34", None)
    c = parse_dnsmasq_line(
        "Dec  2 08:01:02 dnsmasq[812]: 7 192.168.50.9/40000 cached www.example.org is <CNAME>", NOW)
    assert (c.kind, c.value, c.ts) == ("cached", "<CNAME>", "2026-12-02T07:01:02.000Z")
    g = parse_dnsmasq_line(
        "Dec  3 18:20:06 dnsmasq[812]: 8 192.168.50.9/40001 config nids.lan is 192.168.50.1", NOW)
    assert (g.kind, g.value) == ("config", "192.168.50.1")
    # IPv6 en el cliente, sufijo DNSSEC y NODATA con espacio-guion.
    v6 = parse_dnsmasq_line(
        "Dec  3 18:20:07 dnsmasq[812]: 9 fd00::23/5353 query[AAAA] example.com from fd00::23", NOW)
    assert (v6.client_ip, v6.qtype) == ("fd00::23", "AAAA")
    s = parse_dnsmasq_line(
        "Dec  3 18:20:07 dnsmasq[812]: 9 fd00::23/5353 reply example.com is 2606:2800::1"
        " (DNSSEC signed)", NOW)
    assert s.value == "2606:2800::1"
    nd = parse_dnsmasq_line(
        "Dec  3 18:20:07 dnsmasq[812]: 9 fd00::23/5353 reply example.com is NODATA-IPv6", NOW)
    assert nd.value == "NODATA-IPv6"


def test_parse_local_sources_are_config():
    # dnsmasq pone como origen DHCP, la ruta del fichero hosts o auth en vez de
    # reply/cached/config; se tratan como config (respuesta local, cached=True).
    lines = {
        "DHCP": "Dec  3 18:20:06 dnsmasq[812]: 8 192.168.50.9/40001 DHCP movil.lan is 192.168.50.23",
        "hosts": "Dec  3 18:20:06 dnsmasq[812]: 8 192.168.50.9/40001 /etc/hosts nids.lan is 192.168.50.1",
        "auth": "Dec  3 18:20:06 dnsmasq[812]: 8 192.168.50.9/40001 auth zona.lan is 192.168.50.2",
    }
    for source, line in lines.items():
        ev = parse_dnsmasq_line(line, NOW)
        assert ev is not None, source
        assert ev.kind == "config", source
        assert ev.value.startswith("192.168.50."), source
        a = DnsAssembler(quiet_ms=1000)
        a.feed(_q(8, ev.qname, client="192.168.50.9"), 0)
        a.feed(ev, 0)
        (rec,) = a.flush(0, force=True)
        assert (rec["cached"], rec["result"], rec["answers"]) == (True, "respuesta", [ev.value])
        validate_record(FILES["dns"], rec)


def test_parse_ignores_other_lines():
    others = [
        F1,
        "Dec  3 18:00:00 dnsmasq[812]: started, version 2.93 cachesize 150",
        "Dec  3 18:00:00 dnsmasq[812]: compile time options: IPv6 GNU-getopt DBus",
        "Dec  3 18:00:01 dnsmasq-dhcp[812]: DHCPACK(br-nids) 192.168.50.23 02:11:22:33:44:55 movil",
        "Dec  3 18:00:02 dnsmasq[812]: 12 192.168.50.23/5000 dnssec-query[DS] example.com to 1.1.1.1",
        "basura sin formato",
        "",
        "Dec 99 18:20:05 dnsmasq[812]: 41 192.168.50.23/53211 query[A] example.com from 192.168.50.23",
        "Dec  3 18:20:05 dnsmasq[812]: 41 no-es-ip/53211 query[A] example.com from no-es-ip",
    ]
    for line in others:
        assert parse_dnsmasq_line(line, NOW) is None, line


def test_parse_year_rollover():
    jan2 = datetime(2027, 1, 2, 10, 0, 0, tzinfo=TZ)
    ev = parse_dnsmasq_line(Q1.replace("Dec  3 18:20:05", "Dec 31 23:59:58"), jan2)
    assert ev.ts == "2026-12-31T22:59:58.000Z"
    # Una línea de hoy sigue en el año de `now`.
    ev2 = parse_dnsmasq_line(Q1.replace("Dec  3 18:20:05", "Jan  2 09:59:00"), jan2)
    assert ev2.ts == "2027-01-02T08:59:00.000Z"


# --- DnsAssembler -------------------------------------------------------------------------

def test_assembler_groups_answers_by_serial():
    a = DnsAssembler(quiet_ms=2000)
    out = []
    out += a.feed(_q(1, "a.example"), 0)
    out += a.feed(_q(2, "b.example", client="192.168.50.24"), 0)
    out += a.feed(_ev(1, "reply", "<CNAME>", qname="a.example"), 100)
    out += a.feed(_ev(1, "reply", "10.0.0.1", qname="cdn.example"), 200)
    out += a.feed(_ev(2, "reply", "10.0.0.9", qname="b.example"), 300)
    out += a.feed(_ev(1, "reply", "10.0.0.2", qname="cdn.example"), 400)
    out += a.feed(_ev(99, "reply", "10.9.9.9", qname="x.example"), 400)  # serial desconocido
    assert out == []
    assert a.flush(2100) == []  # la 1 tuvo actividad a los 400 ms
    first = a.flush(2300)
    assert [r["qname"] for r in first] == ["b.example"]
    rest = a.flush(2400)
    assert rest == [{"ts": "2026-12-03T17:20:05.000Z", "client_ip": "192.168.50.23",
                     "qname": "a.example", "qtype": "A", "answers": ["10.0.0.1", "10.0.0.2"],
                     "cached": False, "result": "respuesta"}]
    for rec in first + rest:
        validate_record(FILES["dns"], rec)
    assert a.flush(10_000, force=True) == []


def test_assembler_nxdomain_nodata_and_no_answer():
    a = DnsAssembler(quiet_ms=1000)
    a.feed(_q(1, "nx.example"), 0)
    a.feed(_ev(1, "reply", "NXDOMAIN", qname="nx.example"), 0)
    a.feed(_q(2, "nd.example", "AAAA"), 0)
    a.feed(_ev(2, "reply", "NODATA-IPv6", qname="nd.example"), 0)
    a.feed(_q(3, "silencio.example"), 0)
    a.feed(_q(4, "txt.example", "TXT"), 0)
    a.feed(_ev(4, "reply", "<TXT>", qname="txt.example"), 0)
    recs = {r["qname"]: r for r in a.flush(1000)}
    assert recs["nx.example"]["result"] == "nxdomain"
    assert recs["nd.example"]["result"] == "nodata"
    assert recs["silencio.example"]["result"] == "sin_respuesta"
    assert recs["txt.example"]["result"] == "sin_respuesta"
    assert all(r["answers"] == [] for r in recs.values())
    for rec in recs.values():
        validate_record(FILES["dns"], rec)


def test_assembler_cached_flag():
    a = DnsAssembler(quiet_ms=1000)
    a.feed(_q(1, "c.example"), 0)
    a.feed(_ev(1, "cached", "10.0.0.1", qname="c.example"), 0)
    a.feed(_q(2, "g.example"), 0)
    a.feed(_ev(2, "config", "192.168.50.1", qname="g.example"), 0)
    a.feed(_q(3, "r.example"), 0)
    a.feed(_ev(3, "reply", "10.0.0.3", qname="r.example"), 0)
    recs = {r["qname"]: r for r in a.flush(0, force=True)}
    assert recs["c.example"]["cached"] is True
    assert recs["g.example"]["cached"] is True
    assert recs["r.example"]["cached"] is False


def test_assembler_bounded_pending():
    a = DnsAssembler(quiet_ms=60_000, max_pending=3)
    out = []
    for serial in range(1, 6):
        out += a.feed(_q(serial, f"q{serial}.example"), serial)
    assert [r["qname"] for r in out] == ["q1.example", "q2.example"]
    assert len(a.flush(10, force=True)) == 3
    # Un serial repetido (dnsmasq reiniciado) cierra la consulta anterior.
    a.feed(_q(7, "viejo.example"), 0)
    again = a.feed(_q(7, "nuevo.example"), 1)
    assert [r["qname"] for r in again] == ["viejo.example"]


# --- concesiones --------------------------------------------------------------------------

LEASES = """\
1796400000 02:11:22:33:44:55 192.168.50.23 movil 01:02:11:22:33:44:55
0 02:AA:BB:CC:DD:EE 192.168.50.30 * *
1796400100 02:00:00:00:00:01 192.168.50.31 portatil
duid 00:01:00:01:2c:5f:aa:bb:02:11:22:33:44:55
1796400200 1234567 fd00::23 movil 00:01:00:01:2c:5f
linea rota
1796400300 no-es-mac 192.168.50.40 x *
abc 02:00:00:00:00:02 192.168.50.41 y *
1796400400 02:00:00:00:00:03 no-es-ip z *
"""


def test_parse_leases_edge_cases():
    leases = parse_leases(LEASES)
    assert sorted(leases) == ["02:00:00:00:00:01", "02:11:22:33:44:55", "02:aa:bb:cc:dd:ee"]
    assert leases["02:aa:bb:cc:dd:ee"] == Lease(mac="02:aa:bb:cc:dd:ee", ip="192.168.50.30",
                                                hostname=None, expires=None)
    movil = leases["02:11:22:33:44:55"]
    assert (movil.ip, movil.hostname) == ("192.168.50.23", "movil")
    assert movil.expires == datetime.fromtimestamp(1796400000, tz=UTC).isoformat(
        timespec="milliseconds").replace("+00:00", "Z")
    assert parse_leases("") == {}


def test_diff_leases_alta_renovacion_baja():
    ts = "2026-12-03T17:20:05.000Z"
    a = Lease("02:00:00:00:00:0a", "192.168.50.10", "a", "2026-12-04T17:00:00.000Z")
    b = Lease("02:00:00:00:00:0b", "192.168.50.11", None, None)
    c = Lease("02:00:00:00:00:0c", "192.168.50.12", "c", None)
    prev = {a.mac: a, b.mac: b, c.mac: c}
    b2 = Lease(b.mac, b.ip, "b", None)
    d = Lease("02:00:00:00:00:0d", "192.168.50.13", "d", "2026-12-04T18:00:00.000Z")
    cur = {a.mac: a, b.mac: b2, d.mac: d}
    out = diff_leases(prev, cur, ts)
    assert [(r["mac"], r["event"]) for r in out] == [
        ("02:00:00:00:00:0b", "renovacion"),
        ("02:00:00:00:00:0c", "baja"),
        ("02:00:00:00:00:0d", "alta"),
    ]
    assert out[1] == {"ts": ts, "event": "baja", "mac": c.mac, "ip": c.ip, "hostname": "c",
                      "expires": None}
    assert out[0]["hostname"] == "b"
    for rec in out:
        validate_record(FILES["leases"], rec)
    assert diff_leases(cur, cur, ts) == []
    a3 = Lease(a.mac, "192.168.50.99", "a", a.expires)
    assert diff_leases({a.mac: a}, {a.mac: a3}, ts)[0]["event"] == "renovacion"


# --- run_collect --------------------------------------------------------------------------

def _query(serial: int, name: str) -> str:
    return (f"Dec  3 18:20:05 dnsmasq[812]: {serial} 192.168.50.23/5{serial:04d} query[A] {name}"
            f" from 192.168.50.23\n"
            f"Dec  3 18:20:05 dnsmasq[812]: {serial} 192.168.50.23/5{serial:04d} reply {name}"
            f" is 10.0.0.{serial}\n")


def _append(path: Path, text: str) -> None:
    with path.open("a") as f:
        f.write(text)


def _read(path: Path) -> list[dict]:
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def test_tail_handles_partial_line_and_truncation(tmp_path):
    log = tmp_path / "dnsmasq.log"
    out = tmp_path / "out"
    leases = tmp_path / "dnsmasq.leases"  # no existe: no hay concesiones
    stop = threading.Event()
    common = dict(poll_s=0, leases_every_s=0, stop=stop, now=lambda: NOW)

    # 1) El fichero aún no existe: espera sin fallar.
    stats = run_collect(str(out), str(log), str(leases), max_loops=2, **common)
    assert stats == {"dns": 0, "leases": 0, "bad_lines": 0}

    # 2) Línea a medias: no se procesa hasta que se completa.
    text = _query(1, "uno.example") + _query(2, "dos.example")
    cut = len(_query(1, "uno.example")) + 30
    log.write_text(text[:cut])
    stats = run_collect(str(out), str(log), str(leases), from_start=True, max_loops=1, **common)
    # Con force=True al final sale la 1 (completa); la 2 quedó sin línea de consulta completa.
    assert [r["qname"] for r in _read(out / FILES["dns"])] == ["uno.example"]

    # 3) Seguir un fichero a lo largo de varias vueltas con escritura parcial,
    #    truncado y sustitución (otro inodo), en un solo run_collect.
    out2 = tmp_path / "out2"
    log.write_text("")
    new_log = tmp_path / "dnsmasq.log.new"

    def replace_file():
        new_log.write_text(_query(4, "cuatro.example") + _query(5, "cinco.example"))
        os.replace(new_log, log)  # como un logrotate sin copytruncate: otro inodo

    # `now()` se llama una vez al arrancar y una al principio de cada vuelta.
    steps = iter([
        None,                                                       # arranque
        lambda: log.write_text(text[:cut]),                         # línea a medias
        lambda: _append(log, text[cut:]),                    # se completa
        lambda: log.write_text(_query(3, "tres.example")),          # truncado (más corto)
        replace_file,                                               # nuevo inodo
        lambda: _append(log, "Dec  3 18:20:05 dnsmasq[812]: 6 192.168.50.23/1 query[A]"),
    ])

    def now():
        step = next(steps, None)
        if step:
            step()
        return NOW

    stats = run_collect(str(out2), str(log), str(leases), poll_s=0, leases_every_s=0,
                        from_start=True, max_loops=7, now=now)
    names = [r["qname"] for r in _read(out2 / FILES["dns"])]
    assert sorted(names) == sorted(["uno.example", "dos.example", "tres.example",
                                    "cuatro.example", "cinco.example"])
    assert stats["dns"] == 5
    assert stats["bad_lines"] == 0


def test_tail_starts_at_end_unless_from_start(tmp_path):
    log = tmp_path / "dnsmasq.log"
    log.write_text(_query(1, "viejo.example"))
    out = tmp_path / "out"
    steps = iter([None, lambda: _append(log, _query(2, "nuevo.example"))])

    def now():
        step = next(steps, None)
        if step:
            step()
        return NOW

    run_collect(str(out), str(log), str(tmp_path / "no.leases"), poll_s=0, leases_every_s=0,
                max_loops=3, now=now)
    assert [r["qname"] for r in _read(out / FILES["dns"])] == ["nuevo.example"]


def test_run_collect_outputs_validate(tmp_path):
    log = tmp_path / "dnsmasq.log"
    log.write_text(
        _query(1, "uno.example")
        + "Dec  3 18:20:06 dnsmasq[812]: 2 192.168.50.24/4000 query[AAAA] nx.example from 192.168.50.24\n"
        + "Dec  3 18:20:06 dnsmasq[812]: 2 192.168.50.24/4000 forwarded nx.example to 1.1.1.1\n"
        + "Dec  3 18:20:06 dnsmasq[812]: 2 192.168.50.24/4000 reply nx.example is NXDOMAIN\n"
        + "esto no es una línea de dnsmasq\n"
    )
    leases = tmp_path / "dnsmasq.leases"
    leases.write_text(LEASES)
    out = tmp_path / "out"
    lease_steps = iter([
        None,
        lambda: leases.write_text(
            "1796400000 02:11:22:33:44:55 192.168.50.23 movil-nuevo *\n"
            "1796400500 02:00:00:00:00:09 192.168.50.50 tablet *\n"),
    ])

    def now():
        step = next(lease_steps, None)
        if step:
            step()
        return NOW

    stats = run_collect(str(out), str(log), str(leases), poll_s=0, leases_every_s=0,
                        from_start=True, max_loops=3, now=now)
    dns_file, leases_file = out / FILES["dns"], out / FILES["leases"]
    assert validate_file(dns_file) == 2
    assert validate_file(leases_file) == stats["leases"]
    assert stats == {"dns": 2, "leases": 3 + 4, "bad_lines": 1}
    events = [(r["event"], r["mac"]) for r in _read(leases_file)]
    assert events[:3] == [("alta", "02:00:00:00:00:01"), ("alta", "02:11:22:33:44:55"),
                          ("alta", "02:aa:bb:cc:dd:ee")]
    assert sorted(events[3:]) == sorted([
        ("baja", "02:00:00:00:00:01"), ("alta", "02:00:00:00:00:09"),
        ("renovacion", "02:11:22:33:44:55"), ("baja", "02:aa:bb:cc:dd:ee")])
    for f in (dns_file, leases_file):
        assert os.stat(f).st_mode & 0o777 == 0o644
