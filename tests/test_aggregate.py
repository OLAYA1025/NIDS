"""Tests de la agregación de alertas por flujo en alertas de ataque."""

from datetime import UTC, datetime

import pytest

from nids.aggregate import AlertAggregator, replay_aggregation

AGG_KEYS = {"ts", "type", "label", "role", "ip", "flows", "confidence",
            "first_ts", "last_ts", "dst_ports", "peers"}
T0 = 1_700_000_000.0  # segundos desde epoch


def _iso(t: float) -> str:
    dt = datetime.fromtimestamp(t, tz=UTC)
    return dt.isoformat(timespec="milliseconds").replace("+00:00", "Z")


def _flow(t: float, src="10.0.0.1", dst="10.0.0.2", dport=80, label="PortScan",
          conf=0.9) -> dict:
    return {"ts": _iso(T0 + t), "src_ip": src, "src_port": 40000, "dst_ip": dst,
            "dst_port": dport, "protocol": 6, "label": label, "confidence": conf}


def _feed(agg: AlertAggregator, flows) -> list[dict]:
    out: list[dict] = []
    for f in flows:
        out.extend(agg.add(f))
    return out


def test_below_min_flows_no_alert():
    agg = AlertAggregator(window_s=60, min_flows=5)
    assert _feed(agg, [_flow(i, dport=1000 + i) for i in range(4)]) == []


def test_fires_once_at_min_flows_with_cooldown():
    agg = AlertAggregator(window_s=60, min_flows=5)
    flows = [_flow(i, dport=1000 + i, conf=0.8 + 0.01 * i) for i in range(5)]
    out = [agg.add(f) for f in flows]
    assert out[:4] == [[], [], [], []]
    assert len(out[4]) == 1
    a = out[4][0]
    assert set(a) == AGG_KEYS
    assert a["type"] == "agregada" and a["role"] == "origen" and a["ip"] == "10.0.0.1"
    assert a["label"] == "PortScan" and a["flows"] == 5
    assert a["ts"] == flows[4]["ts"]
    assert a["first_ts"] == flows[0]["ts"] and a["last_ts"] == flows[4]["ts"]
    assert a["confidence"] == round(sum(f["confidence"] for f in flows) / 5, 4)
    assert a["dst_ports"] == [1000, 1001, 1002, 1003, 1004]
    assert all(type(p) is int for p in a["dst_ports"])
    assert a["peers"] == 1
    # Durante el enfriamiento (hasta ts + 60 s) no vuelve a disparar.
    assert _feed(agg, [_flow(5 + i * 0.5) for i in range(20)]) == []
    # Pasado el enfriamiento, vuelve a acumular desde cero.
    later = [_flow(70 + i) for i in range(5)]
    again = _feed(agg, later)
    assert len(again) == 1 and again[0]["flows"] == 5
    assert again[0]["first_ts"] == later[0]["ts"]


def test_dst_ports_at_most_ten_sorted():
    agg = AlertAggregator(window_s=60, min_flows=15)
    out = _feed(agg, [_flow(i, dport=2000 - i) for i in range(15)])
    assert out[0]["dst_ports"] == sorted(2000 - i for i in range(15))[:10]


def test_window_expires_old_flows():
    agg = AlertAggregator(window_s=10, min_flows=3)
    # Dos flujos, luego un hueco mayor que la ventana: no deben sumar.
    assert _feed(agg, [_flow(0), _flow(1), _flow(20), _flow(21)]) == []
    out = agg.add(_flow(22))
    assert len(out) == 1 and out[0]["flows"] == 3
    assert out[0]["first_ts"] == _flow(20)["ts"]


def test_out_of_order_flows_counted():
    agg = AlertAggregator(window_s=60, min_flows=4)
    # nfstream emite al expirar: un flujo más antiguo puede llegar después.
    out = _feed(agg, [_flow(10), _flow(12), _flow(3), _flow(11)])
    assert len(out) == 1 and out[0]["flows"] == 4
    assert out[0]["first_ts"] == _flow(3)["ts"]
    assert out[0]["last_ts"] == _flow(12)["ts"]
    assert out[0]["ts"] == _flow(11)["ts"]  # el flujo que hace disparar


def test_flow_older_than_window_is_ignored():
    agg = AlertAggregator(window_s=10, min_flows=3)
    assert _feed(agg, [_flow(100), _flow(101), _flow(50)]) == []
    out = agg.add(_flow(102))
    assert len(out) == 1 and out[0]["flows"] == 3


def test_destination_rule_needs_distinct_sources():
    agg = AlertAggregator(window_s=60, min_flows=6, min_sources_dst=3)
    # Dos orígenes con 3 flujos cada uno: ninguna clave de origen llega a 6 y
    # el destino tiene 6 flujos pero solo 2 orígenes.
    two = [_flow(i, src=f"10.0.1.{i % 2}", label="DDoS") for i in range(6)]
    assert _feed(agg, two) == []
    # Un tercer origen: el destino ya tiene 7 flujos de 3 orígenes.
    out = agg.add(_flow(7, src="10.0.1.9", label="DDoS"))
    assert len(out) == 1
    a = out[0]
    assert a["role"] == "destino" and a["ip"] == "10.0.0.2" and a["label"] == "DDoS"
    assert a["flows"] == 7 and a["peers"] == 3


def test_single_source_attack_gives_one_alert():
    # Con la regla de destino por defecto (3 orígenes), un atacante largo da una alerta.
    agg = AlertAggregator(window_s=60, min_flows=5)
    out = _feed(agg, [_flow(i * 0.1, label="DoS") for i in range(40)])
    assert len(out) == 1 and out[0]["role"] == "origen"
    # min_sources_dst=1 aísla la deduplicación: los 5 flujos de la alerta de
    # origen salen de la ventana de destino, así que 4 más no llegan a 5.
    agg = AlertAggregator(window_s=60, min_flows=5, min_sources_dst=1)
    out = _feed(agg, [_flow(i * 0.1, label="DoS") for i in range(9)])
    assert len(out) == 1 and out[0]["role"] == "origen"
    # El quinto flujo posterior sí dispara el destino: su ventana solo contiene
    # los flujos que no entraron en la alerta de origen.
    assert agg.add(_flow(1.0, label="DoS"))[0]["role"] == "destino"


def test_labels_are_separate_keys():
    agg = AlertAggregator(window_s=60, min_flows=3)
    flows = [_flow(i, label="PortScan" if i % 2 else "DoS") for i in range(5)]
    out = _feed(agg, flows)
    assert [a["label"] for a in out] == ["DoS"]


def test_memory_is_bounded():
    agg = AlertAggregator(window_s=10, min_flows=1000)
    for i in range(2000):
        agg.add(_flow(i * 0.1, src=f"10.1.{i // 256}.{i % 256}", dst=f"10.2.{i // 256}.{i % 256}"))
    # Solo quedan claves con flujos de los últimos 10 s (unos 100 flujos).
    assert agg.n_keys() <= 2 * 110


def test_invalid_parameters_rejected():
    with pytest.raises(ValueError):
        AlertAggregator(window_s=0)
    with pytest.raises(ValueError):
        AlertAggregator(min_flows=0)
    with pytest.raises(ValueError):
        AlertAggregator(min_sources_dst=0)


def test_replay_aggregation_matches_incremental():
    flows = ([_flow(i * 0.2, dport=i) for i in range(50)]
             + [_flow(5 + i, src=f"10.0.3.{i % 4}", dst="10.0.0.9", label="DDoS")
                for i in range(40)])
    flows.sort(key=lambda f: f["ts"])
    agg = AlertAggregator(window_s=30, min_flows=8)
    expected = _feed(agg, flows)
    assert expected  # el escenario dispara algo
    assert replay_aggregation(flows, window_s=30, min_flows=8) == expected
    assert replay_aggregation(flows, window_s=30, min_flows=8) == expected  # sin estado
