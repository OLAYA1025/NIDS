"""Tests del generador de datos de prueba inventados (`nids.fakedata`).

Se genera un solo día con `scale` pequeño y un `end` fijo para que sean
rápidos y no dependan de la hora del sistema.
"""

import json
import threading
from collections import Counter
from datetime import UTC, datetime, timedelta
from pathlib import Path

import pytest

from nids import fakedata
from nids.contract import CONTRACT_DIR, FILES, validate_file

END = datetime(2026, 12, 4, 5, 0, tzinfo=UTC)  # medianoche en Colombia (UTC-5)
KW = {"days": 1, "seed": 7, "end": END, "scale": 0.05}
EXAMPLES = CONTRACT_DIR / "examples"
COLOMBIA = timedelta(hours=-5)


def _read(path: Path) -> list[dict]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line]


@pytest.fixture(scope="module")
def sample(tmp_path_factory) -> Path:
    out = tmp_path_factory.mktemp("sample")
    counts = fakedata.generate(out, **KW)
    assert set(counts) == set(FILES.values())
    return out


def _load(directory: Path) -> dict[str, list[dict]]:
    return {name: _read(directory / name) for name in FILES.values()}


def _ms(ts: str) -> float:
    return datetime.fromisoformat(ts).timestamp() * 1000


def test_generate_outputs_validate(sample):
    counts = json.loads(json.dumps(fakedata.generate(sample.parent / "again", **KW)))
    for name in FILES.values():
        n = validate_file(sample / name)
        assert n > 0, name
        assert n == counts[name], name
        assert (sample / name).stat().st_mode & 0o777 == 0o644, name


def test_generate_is_deterministic(sample, tmp_path):
    fakedata.generate(tmp_path, **KW)
    for name in FILES.values():
        assert (tmp_path / name).read_bytes() == (sample / name).read_bytes(), name


def test_generate_different_seed_differs(sample, tmp_path):
    fakedata.generate(tmp_path, **{**KW, "seed": 8})
    assert (tmp_path / FILES["traffic"]).read_bytes() != (sample / FILES["traffic"]).read_bytes()


def test_generate_has_every_attack_class_and_ddos_destination_role(sample):
    alerts = _read(sample / FILES["alerts"])
    labels = Counter(a["label"] for a in alerts)
    assert set(labels) == {"PortScan", "DoS", "DDoS", "FuerzaBruta"}
    ddos_dst = [a for a in alerts if a["label"] == "DDoS" and a["role"] == "destino"]
    assert ddos_dst and all(a["peers"] >= 3 for a in ddos_dst)
    fb = [a for a in alerts if a["label"] == "FuerzaBruta"]
    assert all(a["target"] == fakedata.GATEWAY_IP and a["dst_ports"] == [22] for a in fb)
    # dos ataques de fuerza bruta distintos (cada uno puede dar varias alertas)
    starts = sorted(_ms(a["first_ts"]) for a in fb)
    assert starts[-1] - starts[0] > 10 * 60_000
    # candidatas a falsa alarma: un móvil, justo por encima del umbral
    phones = {d.ip for d in fakedata.DEVICES if d.kind == "movil"}
    false_alarms = [a for a in alerts if a["ip"] in phones]
    assert 2 <= len(false_alarms) <= 3
    assert all(20 <= a["flows"] <= 25 for a in false_alarms)
    assert _read(sample / FILES["lowconf"])


def test_alerts_files_are_time_ordered(sample):
    for name, key in [(FILES["alerts"], "ts"), (FILES["flow_alerts"], "ts"),
                      (FILES["traffic"], "last_ts"), (FILES["dns"], "ts"),
                      (FILES["leases"], "ts")]:
        times = [_ms(r[key]) for r in _read(sample / name)]
        assert times == sorted(times), name


def test_alert_flow_ids_resolve(sample):
    data = _load(sample)
    traffic_ids = {r["flow_id"] for r in data[FILES["traffic"]]}
    flow_ids = {r["flow_id"] for r in data[FILES["flow_alerts"]]}
    alert_ids = {a["alert_id"] for a in data[FILES["alerts"]]}
    assert len(traffic_ids) == len(data[FILES["traffic"]])  # sin repetidos
    assert flow_ids <= traffic_ids
    assert {r["flow_id"] for r in data[FILES["lowconf"]]} <= traffic_ids
    for a in data[FILES["alerts"]]:
        assert set(a["flow_ids"]) <= flow_ids
        assert len(a["flow_ids"]) == a["flows"]
    linked = {r["alert_id"] for r in data[FILES["flow_alerts"]] if "alert_id" in r}
    assert linked and linked <= alert_ids


def test_dns_precedes_connections(sample):
    """Cada conexión a un dominio tiene, del mismo cliente y con esa IP, una
    respuesta DNS anterior dentro de la caché del dispositivo (salvo los trozos
    `corte` que continúan un flujo largo)."""
    from nids.fakedata.catalog import DEVICE_DNS_TTL_S

    data = _load(sample)
    ip_domains = {ip for d in fakedata.DOMAINS for ip in d.ips}
    answers: dict[tuple[str, str], list[float]] = {}
    for r in data[FILES["dns"]]:
        for ip in r["answers"]:
            answers.setdefault((r["client_ip"], ip), []).append(_ms(r["ts"]))
    window = DEVICE_DNS_TTL_S[1] * 1000
    cut: set[tuple] = set()  # 5-tuplas cortadas por nfstream (la siguiente es continuación)
    checked = 0
    bad = []
    for f in sorted(data[FILES["traffic"]], key=lambda f: _ms(f["first_ts"])):
        key = (f["src_ip"], f["src_port"], f["dst_ip"], f["dst_port"], f["protocol"])
        continuation = key in cut
        if f["expiration"] == "corte":
            cut.add(key)
        if f["dst_ip"] not in ip_domains or continuation:
            continue
        t = _ms(f["first_ts"])
        times = answers.get((f["src_ip"], f["dst_ip"]), [])
        if not any(t - window <= a <= t for a in times):
            bad.append((f["first_ts"], f["src_ip"], f["dst_ip"]))
        checked += 1
    assert not bad, bad[:5]
    assert checked > 50


def test_dnsmasq_cached_follows_uncached_query(sample):
    """`cached: true` solo si dnsmasq respondió antes ese nombre sin caché, dentro de su TTL."""
    from nids.fakedata.catalog import DNSMASQ_TTL_S

    uncached: dict[str, list[float]] = {}
    bad = []
    for r in _read(sample / FILES["dns"]):
        t = _ms(r["ts"])
        if r["cached"]:
            prev = uncached.get(r["qname"], [])
            if not any(t - DNSMASQ_TTL_S * 1000 <= a <= t for a in prev):
                bad.append((r["ts"], r["qname"]))
        elif r["qtype"] == "A":
            uncached.setdefault(r["qname"], []).append(t)
    assert not bad, bad[:5]


def test_leases_include_alta_renovacion_baja(sample):
    leases = _read(sample / FILES["leases"])
    events = Counter(r["event"] for r in leases)
    assert events["alta"] >= 7 and events["renovacion"] >= 7 and events["baja"] == 1
    start = _ms(leases[0]["ts"])
    first = [r for r in leases if _ms(r["ts"]) == start]
    assert all(r["event"] == "alta" for r in first)
    gone = next(r for r in leases if r["event"] == "baja")
    late_alta = [r for r in leases if r["event"] == "alta" and _ms(r["ts"]) > start]
    assert len(late_alta) == 1 and late_alta[0]["mac"] != gone["mac"]
    # el que se va deja de generar tráfico; el nuevo empieza después de su alta
    traffic = _read(sample / FILES["traffic"])
    gone_ms = _ms(gone["ts"])
    assert all(_ms(f["first_ts"]) < gone_ms for f in traffic if f["src_mac"] == gone["mac"])
    new_ms = _ms(late_alta[0]["ts"])
    assert all(_ms(f["first_ts"]) >= new_ms for f in traffic if f["src_mac"] == late_alta[0]["mac"])
    # renovación cada 6 h
    renew = sorted(_ms(r["ts"]) for r in leases if r["event"] == "renovacion"
                   and r["mac"] == first[0]["mac"])
    assert renew[0] - start == 6 * 3600_000


def test_night_traffic_lower_than_evening(sample):
    per_hour = Counter()
    for f in _read(sample / FILES["traffic"]):
        local = datetime.fromisoformat(f["first_ts"]) + COLOMBIA
        per_hour[local.hour] += 1
    night = sum(per_hour[h] for h in range(1, 7)) / 6
    evening = sum(per_hour[h] for h in range(18, 23)) / 5
    assert night * 3 < evening


def _identifiers(data: dict[str, list[dict]]) -> tuple[set, set, set]:
    macs, ips, names = set(), set(), set()
    for f in data[FILES["traffic"]]:
        macs |= {f["src_mac"], f["dst_mac"]}
        ips |= {f["src_ip"], f["dst_ip"]}
    for name in (FILES["flow_alerts"], FILES["lowconf"]):
        for f in data[name]:
            ips |= {f["src_ip"], f["dst_ip"]}
    for a in data[FILES["alerts"]]:
        ips.add(a["ip"])
        if "target" in a:
            ips.add(a["target"])
    for r in data[FILES["dns"]]:
        ips.add(r["client_ip"])
        ips |= set(r["answers"])
        names.add(r["qname"])
    for r in data[FILES["leases"]]:
        macs.add(r["mac"])
        ips.add(r["ip"])
        names.add(r["hostname"])
    return macs, ips, names


def test_only_fake_identifiers(sample):
    devices = fakedata.DEVICES + fakedata.ATTACKERS
    allowed_macs = {d.mac for d in devices} | {fakedata.GATEWAY_MAC}
    allowed_macs |= {m.mac for m in fakedata.MULTICAST}
    allowed_ips = {d.ip for d in devices} | {fakedata.GATEWAY_IP}
    allowed_ips |= {m.ip for m in fakedata.MULTICAST}
    allowed_ips |= {ip for d in fakedata.DOMAINS for ip in d.ips}
    allowed_names = {d.name for d in fakedata.DOMAINS} | {d.hostname for d in devices}
    for directory in (sample, EXAMPLES):
        macs, ips, names = _identifiers(_load(directory))
        assert macs <= allowed_macs, (directory, macs - allowed_macs)
        assert ips <= allowed_ips, (directory, ips - allowed_ips)
        assert names <= allowed_names, (directory, names - allowed_names)


def test_constants_shape():
    assert 6 <= len(fakedata.DEVICES) <= 8
    assert len({d.mac for d in fakedata.DEVICES}) == len(fakedata.DEVICES)
    for d in fakedata.DEVICES:
        last = int(d.ip.rsplit(".", 1)[1])
        assert d.ip.startswith("192.168.50.") and 50 <= last <= 150
    assert any(int(d.mac[:2], 16) & 0x02 for d in fakedata.DEVICES)  # MAC aleatoria
    assert any(d.hostname is None for d in fakedata.DEVICES)
    assert [a.ip for a in fakedata.ATTACKERS] == [f"192.168.50.{i}" for i in range(200, 204)]
    assert fakedata.GATEWAY_IP == "192.168.50.1"
    assert 20 <= len(fakedata.DOMAINS) <= 30


@pytest.mark.parametrize("sub", ["data/live", "data/live/x", "data/./live/../live"])
def test_fakedata_refuses_live_dir(sub, tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    with pytest.raises(SystemExit) as e:
        fakedata.generate(Path(sub), **KW)
    assert "data/live" in str(e.value)
    with pytest.raises(SystemExit):
        fakedata.main(["--out-dir", sub, "--days", "1"])
    with pytest.raises(SystemExit):
        fakedata.stream(Path(sub), max_seconds=0.01)
    assert not (tmp_path / "data" / "live").exists()


def test_fakedata_refuses_symlink_into_live_dir(tmp_path, monkeypatch):
    """Un enlace simbólico que apunta dentro de data/live del repositorio se rechaza."""
    repo = tmp_path / "repo"
    live = repo / "data" / "live"
    live.mkdir(parents=True)
    monkeypatch.setattr(fakedata, "LIVE_DIR", live)
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    monkeypatch.chdir(elsewhere)
    link = tmp_path / "link"
    link.symlink_to(live)
    with pytest.raises(SystemExit):
        fakedata.generate(link, **KW)
    (tmp_path / "link2").symlink_to(repo / "data")
    with pytest.raises(SystemExit):
        fakedata.generate(tmp_path / "link2" / "live" / "x", **KW)
    assert list(live.iterdir()) == []


def test_fakedata_refuses_repo_live_dir():
    with pytest.raises(SystemExit):
        fakedata.generate(fakedata.LIVE_DIR / "sub", **KW)


def test_stream_appends_valid_lines(tmp_path):
    (tmp_path / FILES["dns"]).write_text("")  # ya existe: se añade, no se trunca
    before = datetime.now(UTC)
    counts = fakedata.stream(tmp_path, seed=3, speed=200.0, max_seconds=1.5)
    assert counts[FILES["traffic"]] > 0 and counts[FILES["leases"]] > 0
    assert counts[FILES["flow_alerts"]] > 0
    for name in FILES.values():
        path = tmp_path / name
        assert validate_file(path) == counts[name], name
    first = _read(tmp_path / FILES["traffic"])[0]
    assert datetime.fromisoformat(first["first_ts"]) >= before - timedelta(seconds=1)
    last = _read(tmp_path / FILES["traffic"])[-1]
    assert datetime.fromisoformat(last["last_ts"]) <= datetime.now(UTC) + timedelta(seconds=1)
    # una segunda ejecución añade líneas sin borrar las anteriores
    again = fakedata.stream(tmp_path, seed=4, speed=200.0, max_seconds=0.3)
    assert validate_file(tmp_path / FILES["traffic"]) == counts[FILES["traffic"]] + again[FILES["traffic"]]


def test_stream_stops_on_event(tmp_path):
    stop = threading.Event()
    stop.set()
    counts = fakedata.stream(tmp_path, stop=stop, max_seconds=30)
    assert set(counts) == set(FILES.values())


def test_examples_match_write_examples(tmp_path):
    fakedata.write_examples(tmp_path)
    for name in FILES.values():
        assert (tmp_path / name).read_bytes() == (EXAMPLES / name).read_bytes(), name
        assert 0 < validate_file(tmp_path / name) <= 120, name
    alerts = _read(tmp_path / FILES["alerts"])
    assert {a["label"] for a in alerts} == {"PortScan", "DoS", "DDoS", "FuerzaBruta"}
    assert {a["role"] for a in alerts} == {"origen", "destino"}
    events = {r["event"] for r in _read(tmp_path / FILES["leases"])}
    assert events == {"alta", "renovacion", "baja"}


def test_cli_generates(tmp_path, capsys):
    out = tmp_path / "s"
    assert fakedata.main(["--out-dir", str(out), "--days", "0.25", "--scale", "0.02",
                          "--seed", "2"]) == 0
    assert all((out / name).is_file() for name in FILES.values())
    assert "traffic.flows.jsonl" in capsys.readouterr().out
