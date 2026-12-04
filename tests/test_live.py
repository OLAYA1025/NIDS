"""Tests del pipeline en vivo (alertas JSONL). Solo PCAP: nunca interfaces reales."""

import inspect
import json
import logging
import os
import time
import uuid
from pathlib import Path

import numpy as np
import pytest
import torch

from conftest import CLIENT, SCANNER, SCAN_PORTS
from nids import live
from nids.alerts import AlertWriter
from nids.contract import FILES, validate_file
from nids.config import CLASSES, feature_columns
from nids.features import extract_flows, to_feature_matrix
from nids.live import classify_flow, classify_rows, run_live
from nids.models import ResidualMLP, load_artifact, save_artifact, train_model

ALERT_KEYS = {"flow_id", "ts", "src_ip", "src_port", "dst_ip", "dst_port", "protocol", "label",
              "confidence"}
STATS_KEYS = {"flows", "flow_alerts", "alerts", "lowconf", "dropped", "out_of_scope", "traffic",
              "traffic_errors"}
N_TINY_FLOWS = 22
PORTSCAN = CLASSES.index("PortScan")
BENIGNO = CLASSES.index("Benigno")


@pytest.fixture(scope="module")
def tiny_rows(tiny_pcap) -> list[dict]:
    """Flujos del PCAP sintético como dicts (igual que los ve el pipeline)."""
    rows = extract_flows(tiny_pcap).to_dict(orient="records")
    for row in rows:
        row["flow_id"] = str(uuid.uuid4())  # como hace run_live al sacarla de la cola
    return rows


@pytest.fixture(scope="module")
def artifact_path(tmp_path_factory, tiny_pcap) -> str:
    """Artefacto real (ResidualMLP pequeña) que aprende: barrido SYN -> PortScan.

    Se entrena con los propios flujos del PCAP: los del escáner como PortScan y
    la conversación TCP y el ICMP como Benigno (repetidos para equilibrar).
    """
    df = extract_flows(tiny_pcap)
    X = to_feature_matrix(df)
    y = np.where(df["src_ip"] == SCANNER, PORTSCAN, BENIGNO).astype(np.int64)
    benign = y == BENIGNO
    X = np.vstack([X, np.repeat(X[benign], 10, axis=0)])
    y = np.concatenate([y, np.repeat(y[benign], 10)])
    torch.manual_seed(0)
    model = ResidualMLP(X.shape[1], len(CLASSES), width=16, n_blocks=1, dropout=0.0)
    out = train_model(model, X, y, X, y, epochs=40, lr=1e-2, batch_size=16, patience=40, seed=0)
    path = tmp_path_factory.mktemp("art") / "m.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES,
                  feature_columns(), "residual_mlp")
    return str(path)


@pytest.fixture(scope="module")
def artifact(artifact_path):
    return load_artifact(artifact_path)


def _scan_row(rows):
    return next(r for r in rows if r["src_ip"] == SCANNER)


def _tcp_row(rows):
    return next(r for r in rows if r["src_ip"] == CLIENT and r["protocol"] == 6)


# --- classify ---------------------------------------------------------------------


def test_classify_flow_benign_returns_none(artifact, tiny_rows):
    assert classify_flow(artifact, _tcp_row(tiny_rows), 0.0) is None


def test_classify_flow_below_threshold_returns_none(artifact, tiny_rows):
    row = _scan_row(tiny_rows)
    alert = classify_flow(artifact, row, 0.0)
    assert alert is not None and alert["label"] == "PortScan"
    assert classify_flow(artifact, row, alert["confidence"] + 0.01) is None


def test_classify_rows_lowconf_goes_to_lowconf(artifact, tiny_rows):
    row = _scan_row(tiny_rows)
    alerts, lowconf = classify_rows(artifact, [row], 1.01)
    assert alerts == []
    assert len(lowconf) == 1 and lowconf[0]["label"] == "PortScan"
    alerts, lowconf = classify_rows(artifact, [row, _tcp_row(tiny_rows)], 0.0)
    assert len(alerts) == 1 and lowconf == []
    assert classify_rows(artifact, [], 0.5) == ([], [])


def test_alert_has_exact_keys_and_types(artifact, tiny_rows):
    row = _scan_row(tiny_rows)
    alert = classify_flow(artifact, row, 0.0)
    assert set(alert) == ALERT_KEYS
    assert alert["src_ip"] == SCANNER and alert["src_port"] == 55555
    assert alert["dst_port"] in SCAN_PORTS
    for k in ("src_port", "dst_port", "protocol"):
        assert type(alert[k]) is int
    assert alert["protocol"] == 6
    assert type(alert["confidence"]) is float
    assert alert["confidence"] == round(alert["confidence"], 4)
    assert 0.0 <= alert["confidence"] <= 1.0
    assert alert["ts"].endswith("Z")
    assert alert["ts"].startswith("2023-11-14T22:13:")  # epoch 1_700_000_000 s en UTC
    json.dumps(alert)  # serializable


# --- orientación ------------------------------------------------------------------


def _row(src_ip, src_port, dst_ip, dst_port, **extra):
    return dict(src_ip=src_ip, src_port=src_port, dst_ip=dst_ip, dst_port=dst_port,
                protocol=6, bidirectional_last_seen_ms=1_700_000_000_000,
                flow_id="3f2b8c1e-5d4a-4c6b-9e7f-1a2b3c4d5e6f", **extra)


def test_orient_swaps_server_first_flow():
    # Fragmento de conexión cuyo primer paquete fue la respuesta del servidor.
    row = _row("192.168.50.1", 80, "192.168.50.66", 45000)
    assert live.orient_endpoints(row) == ("192.168.50.66", 45000, "192.168.50.1", 80)
    assert live.EPHEMERAL_MIN == 32768
    # Límite exacto: 32768 ya es efímero.
    row = _row("192.168.50.1", 22, "192.168.50.66", 32768)
    assert live.orient_endpoints(row) == ("192.168.50.66", 32768, "192.168.50.1", 22)


def test_orient_keeps_when_both_ephemeral_or_both_low():
    cases = [
        _row("10.0.0.1", 40000, "10.0.0.2", 50000),   # ambos efímeros
        _row("10.0.0.1", 53, "10.0.0.2", 123),        # ambos bajos
        _row("10.0.0.1", 45000, "10.0.0.2", 80),      # ya orientado (cliente -> servidor)
        _row("10.0.0.1", 32767, "10.0.0.2", 32767),   # justo por debajo del límite
    ]
    for row in cases:
        expected = (row["src_ip"], row["src_port"], row["dst_ip"], row["dst_port"])
        assert live.orient_endpoints(row) == expected
    # Puertos ausentes (ICMP o filas raras): cuentan como 0 y son int.
    out = live.orient_endpoints(_row("10.0.0.1", None, "10.0.0.2", float("nan")))
    assert out == ("10.0.0.1", 0, "10.0.0.2", 0)
    out = live.orient_endpoints(_row("10.0.0.1", np.int64(443), "10.0.0.2", np.int64(50000)))
    assert out == ("10.0.0.2", 50000, "10.0.0.1", 443)
    assert all(type(v) is int for v in (out[1], out[3]))


def test_alert_uses_oriented_endpoints(artifact, tiny_rows):
    row = _row("192.168.50.1", 80, "192.168.50.66", 45000)
    before = dict(row)
    a = live._make_alert(row, "DoS", 0.9)
    assert (a["src_ip"], a["src_port"], a["dst_ip"], a["dst_port"]) == (
        "192.168.50.66", 45000, "192.168.50.1", 80)
    assert row == before  # la fila (y por tanto las features) no cambia
    # classify_rows: la alerta sale orientada, la predicción no depende del orden.
    scan = _scan_row(tiny_rows)
    flipped = dict(scan, src_ip=scan["dst_ip"], dst_ip=scan["src_ip"],
                   src_port=scan["dst_port"], dst_port=scan["src_port"])
    plain = classify_flow(artifact, scan, 0.0)
    swapped = classify_flow(artifact, flipped, 0.0)
    assert swapped == plain
    assert plain["src_ip"] == SCANNER and plain["src_port"] == 55555


# --- AlertWriter ------------------------------------------------------------------


def test_alert_writer_appends_valid_jsonl(tmp_path, capsys):
    path = tmp_path / "sub" / "alerts.jsonl"
    a1 = {"ts": "2023-11-14T22:13:20.000Z", "src_ip": "1.1.1.1", "src_port": 1,
          "dst_ip": "2.2.2.2", "dst_port": 2, "protocol": 6, "label": "PortScan",
          "confidence": 0.9}
    a2 = dict(a1, label="DoS")
    with AlertWriter(str(path)) as w:
        w.write(a1)
        # Se vuelca tras cada escritura: ya visible antes de cerrar.
        assert json.loads(path.read_text().splitlines()[0]) == a1
    with AlertWriter(str(path)) as w:  # reabrir añade, no sobrescribe
        w.write(a2)
    lines = path.read_text().splitlines()
    assert [json.loads(line) for line in lines] == [a1, a2]
    out = capsys.readouterr().out
    assert "PortScan" in out and "DoS" in out and "1.1.1.1" in out


def test_alert_writer_prints_aggregated_alerts(tmp_path, capsys):
    agg = {"ts": "2023-11-14T22:13:20.000Z", "type": "agregada", "label": "PortScan",
           "role": "origen", "ip": "1.1.1.1", "flows": 42, "confidence": 0.91234,
           "first_ts": "2023-11-14T22:13:00.000Z", "last_ts": "2023-11-14T22:13:20.000Z",
           "dst_ports": [22, 80], "peers": 1}
    path = tmp_path / "alerts.jsonl"
    with AlertWriter(str(path), window_s=60.0) as w:
        w.write(agg)
        w.write(dict(agg, role="destino", ip="2.2.2.2"))
    assert [json.loads(line) for line in path.read_text().splitlines()][0] == agg
    out = capsys.readouterr().out.splitlines()
    assert out[0] == ("[ATAQUE] 2023-11-14T22:13:20.000Z PortScan desde 1.1.1.1: "
                      "42 flujos en 60s (confianza media 0.91, puertos 22, 80)")
    assert out[1].startswith("[ATAQUE] 2023-11-14T22:13:20.000Z PortScan hacia 2.2.2.2: ")


def test_alert_writer_uses_class_window(tmp_path, capsys):
    agg = {"ts": "2023-11-14T22:13:20.000Z", "type": "agregada", "label": "FuerzaBruta",
           "role": "origen", "ip": "1.1.1.1", "flows": 10, "confidence": 0.9,
           "first_ts": "2023-11-14T22:12:00.000Z", "last_ts": "2023-11-14T22:13:20.000Z",
           "dst_ports": [22], "peers": 1}
    windows = {"FuerzaBruta": 120.0}
    with AlertWriter(str(tmp_path / "a.jsonl"), window_s=lambda lb: windows.get(lb, 60.0)) as w:
        w.write(agg)
        w.write(dict(agg, label="DoS"))
    out = capsys.readouterr().out.splitlines()
    assert "FuerzaBruta desde 1.1.1.1: 10 flujos en 120s" in out[0]
    assert "DoS desde 1.1.1.1: 10 flujos en 60s" in out[1]


def test_alert_writer_without_echo_prints_nothing(tmp_path, capsys):
    a = {"ts": "2023-11-14T22:13:20.000Z", "src_ip": "1.1.1.1", "src_port": 1,
         "dst_ip": "2.2.2.2", "dst_port": 2, "protocol": 6, "label": "PortScan",
         "confidence": 0.9}
    with AlertWriter(str(tmp_path / "f.jsonl"), echo=False) as w:
        w.write(a)
    assert capsys.readouterr().out == ""


# --- run_live ---------------------------------------------------------------------


def test_run_live_on_pcap_replay_emits_alerts(tiny_pcap, artifact_path, tmp_path, capsys):
    # Con los valores por defecto (20 flujos) los 20 del barrido llegan justo
    # a una alerta agregada; el detalle por flujo va aparte, sin eco.
    alerts_path = tmp_path / "alerts.jsonl"
    lowconf_path = tmp_path / "alerts.lowconf.jsonl"
    stats = run_live(tiny_pcap, artifact_path, str(alerts_path), 0.5,
                     lowconf_path=str(lowconf_path))
    flows = [json.loads(line) for line in (tmp_path / "alerts.flows.jsonl").read_text().splitlines()]
    assert set(stats) == STATS_KEYS
    assert stats["flows"] == N_TINY_FLOWS
    assert stats["dropped"] == 0
    assert stats["out_of_scope"] == 0
    assert stats["flow_alerts"] == len(flows) == len(SCAN_PORTS)
    assert all(a["label"] == "PortScan" and a["src_ip"] == SCANNER for a in flows)
    # El flujo que dispara la alerta agregada lleva además su alert_id.
    assert all(ALERT_KEYS <= set(a) <= ALERT_KEYS | {"alert_id"} for a in flows)
    assert sorted(a["dst_port"] for a in flows) == SCAN_PORTS
    agg = [json.loads(line) for line in alerts_path.read_text().splitlines()]
    assert stats["alerts"] == len(agg) == 1
    assert agg[0]["ip"] == SCANNER and agg[0]["flows"] == 20
    assert stats["lowconf"] == 0
    out = capsys.readouterr().out
    assert out.count("[ATAQUE]") == 1 and "[ALERTA]" not in out


def test_run_live_writes_aggregated_and_flow_files(artifact_path, tmp_path, capsys):
    pcap = _scope_pcap(tmp_path / "scan.pcap")  # barrido SYN -> RST (y mDNS fuera de alcance)
    alerts_path = tmp_path / "alerts.jsonl"
    flows_path = tmp_path / "detalle.jsonl"
    stats = run_live(pcap, artifact_path, str(alerts_path), 0.5,
                     agg_window_s=60.0, agg_min_flows=5, flows_path=str(flows_path))
    agg = [json.loads(line) for line in alerts_path.read_text().splitlines()]
    flows = [json.loads(line) for line in flows_path.read_text().splitlines()]
    assert not (tmp_path / "alerts.flows.jsonl").exists()
    assert stats["flow_alerts"] == len(flows) == len(SCAN_PORTS)
    # Un solo escáner: una sola alerta agregada (el resto cae en el enfriamiento).
    assert stats["alerts"] == len(agg) == 1
    a = agg[0]
    assert a["type"] == "agregada" and a["role"] == "origen" and a["ip"] == SCANNER
    assert a["label"] == "PortScan" and a["flows"] == 5 and a["peers"] == 1
    assert set(a["dst_ports"]) <= set(SCAN_PORTS)
    out = capsys.readouterr().out
    assert out.count("[ATAQUE]") == 1 and "[ALERTA]" not in out
    assert f"desde {SCANNER}: 5 flujos en 60s" in out


def test_run_live_calibrated_defaults():
    params = inspect.signature(run_live).parameters
    assert params["agg_min_flows"].default == 20 and params["agg_window_s"].default == 60.0


def test_run_live_rejects_invalid_aggregation(tiny_pcap, artifact_path, tmp_path):
    with pytest.raises(ValueError):
        run_live(tiny_pcap, artifact_path, str(tmp_path / "a.jsonl"), agg_min_flows=0)
    with pytest.raises(ValueError):
        run_live(tiny_pcap, artifact_path, str(tmp_path / "a.jsonl"), agg_window_s=0)


def test_run_live_full_queue_drops_and_counts(tiny_pcap, artifact_path, tmp_path):
    def slow_classify(*args, **kwargs):
        time.sleep(0.2)
        return classify_rows(*args, **kwargs)

    stats = run_live(tiny_pcap, artifact_path, str(tmp_path / "a.jsonl"), 0.5,
                     queue_size=1, batch_size=1, _classify=slow_classify)
    assert stats["dropped"] > 0
    assert stats["flows"] + stats["dropped"] == N_TINY_FLOWS


def test_run_live_rejects_artifact_with_wrong_columns(tiny_pcap, artifact, tmp_path, monkeypatch):
    cols = feature_columns()
    bad = tmp_path / "bad.pt"
    save_artifact(str(bad), artifact.model, artifact.scaler_mean, artifact.scaler_std,
                  CLASSES, [cols[1], cols[0]] + cols[2:], "residual_mlp")

    def no_capture(source):
        raise AssertionError("la captura no debe empezar con un artefacto inválido")

    monkeypatch.setattr(live, "iter_flows", no_capture)
    alerts_path = tmp_path / "alerts.jsonl"
    with pytest.raises(ValueError):
        run_live(tiny_pcap, str(bad), str(alerts_path))
    assert not alerts_path.exists()


def test_run_live_propagates_producer_errors(artifact_path, tmp_path, monkeypatch):
    def broken(source):
        raise OSError("no se pudo abrir la fuente")
        yield  # pragma: no cover

    monkeypatch.setattr(live, "iter_flows", broken)
    with pytest.raises(OSError, match="no se pudo abrir"):
        run_live("x.pcap", artifact_path, str(tmp_path / "a.jsonl"))


def test_cli_runs_on_pcap_and_prints_stats(tiny_pcap, artifact_path, tmp_path, capsys):
    alerts_path = tmp_path / "alerts.jsonl"
    live.main(["--source", tiny_pcap, "--model", artifact_path, "--alerts", str(alerts_path),
               "--threshold", "0.5"])
    assert (tmp_path / "alerts.lowconf.jsonl").exists()
    assert (tmp_path / "alerts.flows.jsonl").exists()
    last = capsys.readouterr().out.strip().splitlines()[-1]
    stats = json.loads(last)
    assert stats["flows"] == N_TINY_FLOWS and stats["flow_alerts"] == len(SCAN_PORTS)
    assert stats["alerts"] == 1  # --agg-min-flows por defecto: 20 = len(SCAN_PORTS)


def test_cli_aggregation_flags(tiny_pcap, artifact_path, tmp_path, capsys):
    alerts_path = tmp_path / "alerts.jsonl"
    flows_path = tmp_path / "f.jsonl"
    live.main(["--source", tiny_pcap, "--model", artifact_path, "--alerts", str(alerts_path),
               "--threshold", "0.5", "--agg-window", "30", "--agg-min-flows", "10",
               "--flows", str(flows_path)])
    stats = json.loads(capsys.readouterr().out.strip().splitlines()[-1])
    assert stats["alerts"] == 1 and stats["flow_alerts"] == len(SCAN_PORTS)
    assert len(flows_path.read_text().splitlines()) == len(SCAN_PORTS)
    assert json.loads(alerts_path.read_text())["flows"] == 10


def test_cli_rejects_invalid_aggregation(tiny_pcap, artifact_path, tmp_path, capsys):
    for flag, value in (("--agg-min-flows", "0"), ("--agg-window", "-1")):
        with pytest.raises(SystemExit):
            live.main(["--source", tiny_pcap, "--model", artifact_path,
                       "--alerts", str(tmp_path / "a.jsonl"), flag, value])
    capsys.readouterr()


def test_cli_agg_class_parsing(monkeypatch, tmp_path, capsys):
    seen: list[dict] = []
    monkeypatch.setattr(live, "run_live", lambda *a, **kw: seen.append(kw) or {})
    base = ["--source", "x.pcap", "--model", "m.pt", "--alerts", str(tmp_path / "a.jsonl")]
    live.main(base)
    assert seen[-1]["agg_per_class"] is None  # sin la opción: el dict por defecto
    live.main(base + ["--agg-class", "DoS=30:5"])
    assert seen[-1]["agg_per_class"] == {"FuerzaBruta": (120.0, 10), "DoS": (30.0, 5)}
    live.main(base + ["--agg-class", "FuerzaBruta=90.5:8", "--agg-class", "PortScan=10:3"])
    assert seen[-1]["agg_per_class"] == {"FuerzaBruta": (90.5, 8), "PortScan": (10.0, 3)}
    for bad in ("FuerzaBruta", "FuerzaBruta=120", "FuerzaBruta=a:10", "FuerzaBruta=120:x",
                "Inventada=60:10", "DoS=0:10", "DoS=60:0", "DoS=60:1.5", "=60:10"):
        with pytest.raises(SystemExit):
            live.main(base + ["--agg-class", bad])
    assert len(seen) == 3
    capsys.readouterr()


def test_run_live_passes_per_class(tiny_pcap, artifact_path, tmp_path, capsys):
    # PortScan a 5 flujos: el barrido de 20 da una alerta de 5 con su propia ventana.
    alerts_path = tmp_path / "alerts.jsonl"
    run_live(tiny_pcap, artifact_path, str(alerts_path), 0.5,
             agg_per_class={"PortScan": (30.0, 5)})
    a = json.loads(alerts_path.read_text().splitlines()[0])
    assert a["flows"] == 5
    assert f"desde {SCANNER}: 5 flujos en 30s" in capsys.readouterr().out
    with pytest.raises(ValueError):
        run_live(tiny_pcap, artifact_path, str(tmp_path / "b.jsonl"),
                 agg_per_class={"PortScan": (0.0, 5)})


def _scope_pcap(path) -> str:
    """mDNS (UDP a 224.0.0.251:5353) desde varios puertos + barrido SYN -> RST."""
    from scapy.layers.dns import DNS, DNSQR
    from scapy.layers.inet import IP, TCP, UDP
    from scapy.layers.l2 import Ether
    from scapy.utils import wrpcap

    eth = Ether(src="02:00:00:00:00:01", dst="01:00:5e:00:00:fb")
    t = 1_700_000_100.0
    pkts = []
    for i in range(5):
        p = eth / IP(src=CLIENT, dst="224.0.0.251") / UDP(sport=5353 + i + 1, dport=5353) / DNS(
            qd=DNSQR(qname="_googlecast._tcp.local", qtype="PTR"))
        t += 0.01
        p.time = t
        pkts.append(p)
    eth2 = Ether(src="02:00:00:00:00:01", dst="02:00:00:00:00:02")
    for port in SCAN_PORTS:
        for p in (eth2 / IP(src=SCANNER, dst="192.168.50.20") / TCP(sport=55555, dport=port, flags="S", seq=1),
                  eth2 / IP(src="192.168.50.20", dst=SCANNER) / TCP(sport=port, dport=55555, flags="RA", ack=2)):
            t += 0.001
            p.time = t
            pkts.append(p)
    wrpcap(str(path), pkts)
    return str(path)


def test_run_live_skips_out_of_scope_flows(artifact_path, tmp_path):
    pcap = _scope_pcap(tmp_path / "scope.pcap")
    seen: list[dict] = []

    def spy(artifact, rows, threshold):
        seen.extend(rows)
        return classify_rows(artifact, rows, threshold)

    alerts_path = tmp_path / "alerts.jsonl"
    lowconf_path = tmp_path / "alerts.lowconf.jsonl"
    stats = run_live(pcap, artifact_path, str(alerts_path), 0.0,
                     lowconf_path=str(lowconf_path), _classify=spy)
    assert stats["out_of_scope"] == 5
    assert stats["flows"] == len(SCAN_PORTS) == len(seen)
    assert all(r["dst_ip"] != "224.0.0.251" for r in seen)
    lines = ((tmp_path / "alerts.flows.jsonl").read_text().splitlines()
             + lowconf_path.read_text().splitlines())
    assert all(json.loads(line)["dst_ip"] != "224.0.0.251" for line in lines)
    assert stats["flow_alerts"] + stats["lowconf"] <= len(SCAN_PORTS)


def test_alert_writer_prints_target(tmp_path, capsys):
    agg = {"ts": "2023-11-14T22:13:20.000Z", "type": "agregada", "label": "FuerzaBruta",
           "role": "origen", "ip": "1.1.1.1", "target": "2.2.2.2", "flows": 10,
           "confidence": 0.9, "first_ts": "2023-11-14T22:12:00.000Z",
           "last_ts": "2023-11-14T22:13:20.000Z", "dst_ports": [2222], "peers": 1}
    with AlertWriter(str(tmp_path / "a.jsonl"), window_s=120.0) as w:
        w.write(agg)
    out = capsys.readouterr().out.splitlines()
    assert out[0] == ("[ATAQUE] 2023-11-14T22:13:20.000Z FuerzaBruta desde 1.1.1.1 contra "
                      "2.2.2.2: 10 flujos en 120s (confianza media 0.90, puertos 2222)")


def test_is_swapped_matches_orient_endpoints():
    assert live.is_swapped(_row("10.0.0.1", 443, "10.0.0.2", 50000))
    assert not live.is_swapped(_row("10.0.0.2", 50000, "10.0.0.1", 443))
    assert not live.is_swapped(_row("10.0.0.1", 40000, "10.0.0.2", 50000))
    assert not live.is_swapped(_row("10.0.0.1", 22, "10.0.0.2", 80))


def test_make_alert_carries_flow_id():
    row = _row("192.168.50.66", 45000, "192.168.50.1", 80)
    assert live._make_alert(row, "DoS", 0.9)["flow_id"] == row["flow_id"]


# --- contrato: tráfico y --out-dir -------------------------------------------------


def _jsonl(path) -> list[dict]:
    return [json.loads(line) for line in Path(path).read_text().splitlines() if line.strip()]


def _out_dir_run(source, artifact_path, out_dir, *extra):
    live.main(["--source", source, "--model", artifact_path, "--out-dir", str(out_dir),
               "--threshold", "0.5", *extra])


def test_run_live_out_dir_writes_contract_files(tiny_pcap, artifact_path, tmp_path, capsys):
    out_dir = tmp_path / "live" / "sub"  # se crea si no existe
    _out_dir_run(tiny_pcap, artifact_path, out_dir)
    stats = json.loads(capsys.readouterr().out.strip().splitlines()[-1])
    assert set(stats) == STATS_KEYS
    names = [FILES[k] for k in ("alerts", "flow_alerts", "lowconf", "traffic")]
    assert sorted(p.name for p in out_dir.iterdir()) == sorted(names)
    counts = {name: validate_file(out_dir / name) for name in names}
    assert counts[FILES["traffic"]] == N_TINY_FLOWS == stats["traffic"]
    assert stats["traffic_errors"] == 0
    assert counts[FILES["flow_alerts"]] == len(SCAN_PORTS)
    assert counts[FILES["alerts"]] == 1
    for name in names:
        assert (out_dir / name).stat().st_mode & 0o777 == 0o644


def test_traffic_includes_out_of_scope_flows_marked(artifact_path, tmp_path):
    pcap = _scope_pcap(tmp_path / "scope.pcap")
    traffic_path = tmp_path / FILES["traffic"]
    stats = run_live(pcap, artifact_path, str(tmp_path / "alerts.jsonl"), 0.5,
                     traffic_path=str(traffic_path))
    assert validate_file(traffic_path) == stats["traffic"] == len(SCAN_PORTS) + 5
    rows = _jsonl(traffic_path)
    out = [r for r in rows if not r["in_scope"]]
    assert len(out) == stats["out_of_scope"] == 5
    assert all(r["dst_ip"] == "224.0.0.251" for r in out)
    assert len({r["flow_id"] for r in rows}) == len(rows)


def test_alert_flow_ids_point_to_flow_alerts(tiny_pcap, artifact_path, tmp_path, capsys):
    # PortScan a 5 flujos: una alerta con 5 flow_ids y el resto en enfriamiento.
    _out_dir_run(tiny_pcap, artifact_path, tmp_path, "--agg-class", "PortScan=60:5")
    capsys.readouterr()
    alerts = _jsonl(tmp_path / FILES["alerts"])
    flows = _jsonl(tmp_path / FILES["flow_alerts"])
    traffic_ids = {r["flow_id"] for r in _jsonl(tmp_path / FILES["traffic"])}
    flow_ids = {f["flow_id"] for f in flows}
    assert len(alerts) == 1 and len(alerts[0]["flow_ids"]) == 5
    assert set(alerts[0]["flow_ids"]) <= flow_ids
    assert flow_ids <= traffic_ids
    # Todos los flujos del barrido quedan unidos a la alerta: por flow_ids o por alert_id.
    linked = {f["flow_id"] for f in flows if f.get("alert_id") == alerts[0]["alert_id"]}
    assert linked | set(alerts[0]["flow_ids"]) == flow_ids
    assert all(f.get("alert_id") == alerts[0]["alert_id"] for f in flows
               if f["flow_id"] not in alerts[0]["flow_ids"])


def test_run_live_traffic_write_errors_do_not_stop_alerts(tiny_pcap, artifact_path, tmp_path,
                                                          caplog, capsys):
    if not os.path.exists("/dev/full"):
        pytest.skip("hace falta /dev/full para simular el disco lleno")
    alerts_path = tmp_path / "alerts.jsonl"
    with caplog.at_level(logging.WARNING, logger="nids.live"):
        stats = run_live(tiny_pcap, artifact_path, str(alerts_path), 0.5,
                         traffic_path="/dev/full")
    assert stats["traffic"] == 0
    assert stats["traffic_errors"] == N_TINY_FLOWS
    assert stats["flows"] == N_TINY_FLOWS and stats["alerts"] == 1
    assert len(_jsonl(alerts_path)) == 1
    assert len(_jsonl(tmp_path / "alerts.flows.jsonl")) == len(SCAN_PORTS)
    warnings = [r for r in caplog.records if "tráfico" in r.getMessage()]
    assert 1 <= len(warnings) <= 2  # avisa, como mucho una vez por segundo (más el cierre)
    capsys.readouterr()


def test_run_live_malformed_traffic_row_does_not_stop_alerts(tiny_pcap, artifact_path,
                                                             tmp_path, monkeypatch, caplog):
    # Una fila rara (sin expiration_id) da KeyError al escribir el tráfico: se cuenta
    # como error de tráfico y la clasificación sigue.
    from nids import traffic
    original = traffic.traffic_record

    def without_expiration(row, flow_id, in_scope):
        row = {k: v for k, v in row.items() if k != "expiration_id"}
        return original(row, flow_id, in_scope)

    monkeypatch.setattr(traffic, "traffic_record", without_expiration)
    alerts_path = tmp_path / "alerts.jsonl"
    with caplog.at_level(logging.WARNING, logger="nids.live"):
        stats = run_live(tiny_pcap, artifact_path, str(alerts_path), 0.5,
                         traffic_path=str(tmp_path / FILES["traffic"]))
    assert stats["traffic"] == 0
    assert stats["traffic_errors"] == N_TINY_FLOWS
    assert stats["flows"] == N_TINY_FLOWS and stats["alerts"] == 1
    assert len(_jsonl(alerts_path)) == 1
    assert any("tráfico" in r.getMessage() for r in caplog.records)


def test_alert_writer_creates_0644(tmp_path):
    old = os.umask(0o077)
    try:
        path = tmp_path / "a.jsonl"
        with AlertWriter(str(path), echo=False) as w:
            w.write({"x": 1})
    finally:
        os.umask(old)
    assert path.stat().st_mode & 0o777 == 0o644


def test_cli_out_dir_and_alerts_are_exclusive(monkeypatch, tmp_path, capsys):
    seen: list = []
    monkeypatch.setattr(live, "run_live", lambda *a, **kw: seen.append((a, kw)) or {})
    base = ["--source", "x.pcap", "--model", "m.pt"]
    with pytest.raises(SystemExit):
        live.main(base)  # falta uno de los dos
    with pytest.raises(SystemExit):
        live.main(base + ["--alerts", str(tmp_path / "a.jsonl"), "--out-dir", str(tmp_path)])
    assert seen == []
    # Sin --out-dir: como en la Fase 1, sin fichero de tráfico.
    live.main(base + ["--alerts", str(tmp_path / "a.jsonl")])
    args, kw = seen[-1]
    assert kw.get("traffic_path") is None
    # Con --out-dir: los cuatro nombres de FILES dentro de DIR.
    out = tmp_path / "live"
    live.main(base + ["--out-dir", str(out)])
    args, kw = seen[-1]
    assert out.is_dir()
    assert args[2] == str(out / FILES["alerts"])
    assert kw["flows_path"] == str(out / FILES["flow_alerts"])
    assert kw["lowconf_path"] == str(out / FILES["lowconf"])
    assert kw["traffic_path"] == str(out / FILES["traffic"])
    capsys.readouterr()


def test_cli_out_dir_rejects_flows_and_lowconf(monkeypatch, tmp_path, capsys):
    monkeypatch.setattr(live, "run_live", lambda *a, **kw: pytest.fail("no debe ejecutarse"))
    base = ["--source", "x.pcap", "--model", "m.pt", "--out-dir", str(tmp_path / "o")]
    for flag in ("--flows", "--lowconf"):
        with pytest.raises(SystemExit):
            live.main(base + [flag, str(tmp_path / "f.jsonl")])
    capsys.readouterr()
