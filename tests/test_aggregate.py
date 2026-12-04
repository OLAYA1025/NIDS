"""Tests de la agregación de alertas por flujo en alertas de ataque."""

import inspect
import json
import math
import time
import uuid
from datetime import UTC, datetime
from pathlib import Path

import pytest

from nids.aggregate import AlertAggregator, replay_aggregation
from nids.contract import validate_record

AGG_KEYS = {"ts", "type", "label", "role", "ip", "flows", "confidence",
            "first_ts", "last_ts", "dst_ports", "peers", "alert_id", "flow_ids"}
T0 = 1_700_000_000.0  # segundos desde epoch


def _iso(t: float) -> str:
    dt = datetime.fromtimestamp(t, tz=UTC)
    return dt.isoformat(timespec="milliseconds").replace("+00:00", "Z")


def _flow(t: float, src="10.0.0.1", dst="10.0.0.2", dport=80, label="PortScan",
          conf=0.9) -> dict:
    return {"ts": _iso(T0 + t), "src_ip": src, "src_port": 40000, "dst_ip": dst,
            "dst_port": dport, "protocol": 6, "label": label, "confidence": conf}


def _no_id(alerts: list[dict]) -> list[dict]:
    """Alertas sin `alert_id` (UUID aleatorio) para comparar dos ejecuciones."""
    return [{k: v for k, v in a.items() if k != "alert_id"} for a in alerts]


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
    assert out[0]["ts"] == _flow(12)["ts"]  # "ahora" (mayor ts visto), no el flujo atrasado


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
    # Un tercer origen con un flujo: cada origen cuenta como mucho
    # ceil(6 / 3) = 2 flujos, así que 2 + 2 + 1 = 5 < 6.
    assert agg.add(_flow(7, src="10.0.1.9", label="DDoS")) == []
    # Su segundo flujo completa 2 + 2 + 2 = 6 con 3 orígenes.
    out = agg.add(_flow(8, src="10.0.1.9", label="DDoS"))
    assert len(out) == 1
    a = out[0]
    assert a["role"] == "destino" and a["ip"] == "10.0.0.2" and a["label"] == "DDoS"
    assert a["flows"] == 8 and a["peers"] == 3


def test_single_source_attack_gives_one_alert():
    # Con la regla de destino por defecto (3 orígenes), un atacante largo da una alerta.
    agg = AlertAggregator(window_s=60, min_flows=5)
    out = _feed(agg, [_flow(i * 0.1, label="DoS") for i in range(40)])
    assert len(out) == 1 and out[0]["role"] == "origen"
    # min_sources_dst=1 aísla la deduplicación: los flujos de la alerta de
    # origen salen de la ventana de destino y, durante el enfriamiento del
    # origen, sus flujos no entran en el destino.
    agg = AlertAggregator(window_s=60, min_flows=5, min_sources_dst=1)
    out = _feed(agg, [_flow(i * 0.1, label="DoS") for i in range(40)])
    assert len(out) == 1 and out[0]["role"] == "origen"


def test_labels_are_separate_keys():
    agg = AlertAggregator(window_s=60, min_flows=3)
    flows = [_flow(i, label="PortScan" if i % 2 else "DoS") for i in range(5)]
    out = _feed(agg, flows)
    assert [a["label"] for a in out] == ["DoS"]


def test_memory_is_bounded():
    agg = AlertAggregator(window_s=10, min_flows=1000)
    for i in range(6000):
        agg.add(_flow(i * 0.1, src=f"10.1.{i // 256}.{i % 256}", dst=f"10.2.{i // 256}.{i % 256}"))
    # Solo quedan claves con flujos de los últimos 10 + 300 s (margen para
    # flujos tardíos): unos 3100 flujos de 6000, dos claves por flujo.
    assert agg.n_keys() <= 2 * 3120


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
    expected = _no_id(expected)
    assert _no_id(replay_aggregation(flows, window_s=30, min_flows=8)) == expected
    assert _no_id(replay_aggregation(flows, window_s=30, min_flows=8)) == expected  # sin estado


def test_one_attacker_plus_noise_gives_one_alert():
    # Un atacante (60 flujos en 10 s) y un falso positivo suelto de otros dos
    # equipos hacia la misma víctima: una sola alerta, la del atacante.
    victim = "192.168.50.1"
    flows = [_flow(i / 6, src="192.168.50.66", dst=victim, dport=1 + i) for i in range(60)]
    flows += [_flow(2.05, src="192.168.50.20", dst=victim),
              _flow(4.05, src="192.168.50.21", dst=victim)]
    flows.sort(key=lambda f: f["ts"])
    out = _feed(AlertAggregator(), flows)
    assert [(a["role"], a["ip"]) for a in out] == [("origen", "192.168.50.66")]


def test_long_attack_with_noise_one_alert_per_window():
    victim = "192.168.50.1"
    flows = [_flow(i * 0.5, src="192.168.50.66", dst=victim) for i in range(300)]
    flows += [_flow(3 + i * 10, src="192.168.50.20", dst=victim) for i in range(15)]
    flows += [_flow(8 + i * 10, src="192.168.50.21", dst=victim) for i in range(15)]
    flows.sort(key=lambda f: f["ts"])
    # Ruido de 6 flujos/min por equipo: con min_flows=30 (tope 10 por origen)
    # no llega al destino. Con 20 (tope 7) sí: 7 + 7 + 6 = 20.
    out = _feed(AlertAggregator(min_flows=30), flows)
    assert out
    assert all(a["role"] == "origen" and a["ip"] == "192.168.50.66" for a in out)
    assert len(out) <= math.ceil(150 / 60) + 1


def test_long_attack_with_noise_default_threshold():
    # Con los valores por defecto (20 flujos, tope 7 por origen), ruido de
    # 4 flujos/min por equipo: 7 + 5 + 5 < 20, solo avisa el atacante.
    victim = "192.168.50.1"
    flows = [_flow(i * 0.5, src="192.168.50.66", dst=victim) for i in range(300)]
    flows += [_flow(3 + i * 15, src="192.168.50.20", dst=victim) for i in range(10)]
    flows += [_flow(8 + i * 15, src="192.168.50.21", dst=victim) for i in range(10)]
    flows.sort(key=lambda f: f["ts"])
    out = _feed(AlertAggregator(), flows)
    assert out
    assert all(a["role"] == "origen" and a["ip"] == "192.168.50.66" for a in out)
    assert len(out) <= math.ceil(150 / 60) + 1


def test_ddos_still_fires_destination():
    # Tres orígenes con 12 flujos cada uno: ninguno llega a 30 por sí solo.
    flows = [_flow(i * 0.25 + s * 0.01, src=f"10.0.5.{s}", dst="10.0.0.9", label="DDoS")
             for s in range(3) for i in range(12)]
    flows.sort(key=lambda f: f["ts"])
    out = _feed(AlertAggregator(window_s=60, min_flows=30), flows)
    assert len(out) == 1
    assert out[0]["role"] == "destino" and out[0]["ip"] == "10.0.0.9"
    assert out[0]["peers"] == 3


def test_destination_fire_removes_flows_from_origins():
    # Al disparar el destino, sus flujos salen de las ventanas de origen: el
    # origen más activo no vuelve a avisar con los mismos flujos.
    agg = AlertAggregator(window_s=60, min_flows=6, min_sources_dst=3)
    flows = [_flow(i, src=f"10.0.6.{i % 3}", label="DDoS") for i in range(6)]
    out = _feed(agg, flows)
    assert [a["role"] for a in out] == ["destino"]
    # 5 flujos más de 10.0.6.0 (a otro destino): sin la limpieza serían 7 >= 6.
    assert _feed(agg, [_flow(10 + i, src="10.0.6.0", dst="10.0.0.7", label="DDoS")
                       for i in range(5)]) == []


def test_flood_is_fast():
    # 20 000 flujos de un origen a un destino en 60 s de tiempo de flujo.
    flows = [_flow(i * 0.003, src="10.0.7.1", dst="10.0.7.2", label="DoS") for i in range(20000)]
    for agg in (AlertAggregator(), AlertAggregator(min_flows=10**9)):
        start = time.perf_counter()
        _feed(agg, flows)
        assert time.perf_counter() - start < 1.5


def test_alert_ts_not_before_last_ts():
    agg = AlertAggregator(window_s=60, min_flows=4)
    out = _feed(agg, [_flow(10), _flow(12), _flow(3), _flow(11)])  # dispara un flujo atrasado
    assert len(out) == 1
    assert out[0]["ts"] == _flow(12)["ts"] >= out[0]["last_ts"]
    # El enfriamiento empieza en "ahora" (12 s), no en el flujo que disparó (11 s).
    assert _feed(agg, [_flow(71.2 + i * 0.2) for i in range(4)]) == []


def test_calibrated_defaults():
    # Calibración con datos reales: 20 flujos en 60 s, 3 orígenes por destino.
    agg = AlertAggregator()
    assert (agg.window_s, agg.min_flows, agg.min_sources_dst) == (60.0, 20, 3)
    # Tope por origen en la regla de destino: ceil(20 / 3) = 7.
    flows = [_flow(i * 0.1 + s * 0.01, src=f"10.0.8.{s}", dst="10.0.0.9", label="DDoS")
             for s in range(3) for i in range(7)]
    flows.sort(key=lambda f: f["ts"])
    out = _feed(AlertAggregator(), flows)
    assert [(a["role"], a["peers"]) for a in out] == [("destino", 3)]
    params = inspect.signature(replay_aggregation).parameters
    assert params["min_flows"].default == 20 and params["window_s"].default == 60.0


# --- umbrales por clase -----------------------------------------------------------


def test_per_class_threshold_fires_bruteforce_slowly():
    # hydra en vivo: unos 13 flujos FuerzaBruta por minuto (uno cada 4,6 s).
    brute = [_flow(i * 4.6, src="192.168.50.66", dst="192.168.50.1", dport=22,
                   label="FuerzaBruta") for i in range(60)]
    # Con los valores globales (60 s, 20 flujos) nunca llega a avisar.
    assert _feed(AlertAggregator(per_class={}), brute) == []
    # Por defecto FuerzaBruta usa 120 s y 10 flujos: avisa en el décimo flujo.
    agg = AlertAggregator()
    out = [agg.add(f) for f in brute]
    fired = [i for i, o in enumerate(out) if o]
    assert fired[0] == 9 and out[9][0]["flows"] == 10 and out[9][0]["role"] == "origen"
    # Enfriamiento de 120 s (no 60 s): el siguiente aviso no llega antes.
    assert len(fired) >= 2
    assert brute[fired[1]]["ts"] >= _iso(T0 + 9 * 4.6 + 120)
    assert _no_id(replay_aggregation(brute)) == _no_id(_feed(AlertAggregator(), brute))


def test_per_class_long_window_not_pruned_by_other_classes():
    # Un PortScan rápido hace avanzar "ahora" y el barrido global; los flujos
    # FuerzaBruta de hace más de 60 s (pero menos de 120 s) siguen contando.
    flows = [_flow(i * 11.0, src="10.0.9.1", label="FuerzaBruta") for i in range(10)]
    flows += [_flow(i * 0.5, src="10.0.9.2", dst="10.0.9.3", label="PortScan", conf=0.5)
              for i in range(0, 200, 7)]
    flows.sort(key=lambda f: f["ts"])
    out = _feed(AlertAggregator(min_flows=1000), flows)  # global alto: PortScan no avisa
    assert [(a["label"], a["flows"]) for a in out] == [("FuerzaBruta", 10)]


def test_per_class_destination_cap_and_window():
    # Regla de destino con los valores de la clase: tope ceil(10 / 3) = 4 por origen.
    flows = [_flow(i * 5.0 + s * 0.1, src=f"10.0.10.{s}", dst="10.0.0.9", label="FuerzaBruta")
             for s in range(3) for i in range(4)]
    flows.sort(key=lambda f: f["ts"])
    out = _feed(AlertAggregator(), flows)
    assert [(a["role"], a["peers"]) for a in out] == [("destino", 3)]
    assert out[0]["flows"] == 10


def test_default_class_unchanged():
    agg = AlertAggregator()
    assert agg.per_class == {"FuerzaBruta": (120.0, 10)}
    assert agg.window_s_for("PortScan") == 60.0 and agg.window_s_for("FuerzaBruta") == 120.0
    # Una clase sin umbral propio usa los globales: 19 flujos no avisan, 20 sí.
    flows = [_flow(i, dport=1000 + i) for i in range(20)]
    out = [agg.add(f) for f in flows]
    assert all(o == [] for o in out[:19]) and out[19][0]["flows"] == 20
    # Cambiar otra clase no altera PortScan.
    agg = AlertAggregator(per_class={"DoS": (10.0, 2)})
    assert agg.per_class == {"DoS": (10.0, 2)}
    out = [agg.add(f) for f in flows]
    assert all(o == [] for o in out[:19]) and out[19][0]["flows"] == 20
    # El dict por defecto no se comparte entre instancias.
    AlertAggregator().per_class["FuerzaBruta"] = (1.0, 1)
    assert AlertAggregator().per_class == {"FuerzaBruta": (120.0, 10)}


def test_per_class_invalid_rejected():
    for bad in ({"FuerzaBruta": (0.0, 10)}, {"FuerzaBruta": (60.0, 0)},
                {"Inventada": (60.0, 10)}, {"DoS": (60.0,)}):
        with pytest.raises(ValueError):
            AlertAggregator(per_class=bad)


# --- fuerza bruta: mismo origen contra el mismo destino --------------------------


def test_bruteforce_spread_over_many_targets_no_alert():
    # Tráfico HTTPS normal de un móvil: flujos FuerzaBruta a servidores distintos.
    flows = [_flow(i * 8.0, src="192.168.50.30", dst=f"10.20.0.{i}", dport=443,
                   label="FuerzaBruta") for i in range(15)]
    assert _feed(AlertAggregator(), flows) == []
    assert replay_aggregation(flows) == []


def test_bruteforce_same_target_fires():
    flows = [_flow(i * 12.0, src="192.168.50.66", dst="192.168.50.1", dport=2222,
                   label="FuerzaBruta") for i in range(10)]
    agg = AlertAggregator()
    out = [agg.add(f) for f in flows]
    assert all(o == [] for o in out[:9]) and len(out[9]) == 1
    a = out[9][0]
    assert set(a) == AGG_KEYS | {"target"}
    assert a["role"] == "origen" and a["ip"] == "192.168.50.66"
    assert a["target"] == "192.168.50.1" and a["peers"] == 1 and a["flows"] == 10
    assert _no_id(replay_aggregation(flows)) == _no_id(out[9])
    # Otras clases no llevan "target".
    ps = _feed(AlertAggregator(), [_flow(i, dport=1000 + i) for i in range(20)])
    assert len(ps) == 1 and "target" not in ps[0]


def test_same_target_disabled_restores_old_key():
    flows = [_flow(i * 8.0, src="192.168.50.30", dst=f"10.20.0.{i}", dport=443,
                   label="FuerzaBruta") for i in range(15)]
    for out in (_feed(AlertAggregator(same_target_classes=set()), flows),
                replay_aggregation(flows, same_target_classes=frozenset())):
        assert len(out) == 1
        a = out[0]
        assert set(a) == AGG_KEYS and a["role"] == "origen" and a["ip"] == "192.168.50.30"
        assert a["flows"] == 10 and a["peers"] == 10
    assert AlertAggregator().same_target_classes == frozenset({"FuerzaBruta"})
    # Puede aplicarse a otra clase.
    dos = [_flow(i, dst=f"10.30.0.{i}", label="DoS") for i in range(25)]
    assert _feed(AlertAggregator(same_target_classes={"DoS"}), dos) == []
    with pytest.raises(ValueError):
        AlertAggregator(same_target_classes={"Inventada"})


def test_same_target_destination_fire_removes_flows_from_origins():
    # Al disparar el destino, los flujos salen también de las claves (origen, destino).
    agg = AlertAggregator(min_sources_dst=3)
    flows = [_flow(i * 5.0 + s * 0.1, src=f"10.0.11.{s}", dst="10.0.0.9", label="FuerzaBruta")
             for s in range(3) for i in range(4)]
    flows.sort(key=lambda f: f["ts"])
    out = _feed(agg, flows)
    assert [a["role"] for a in out] == ["destino"]
    # Sin la limpieza, 10.0.11.0 tendría 4 + 6 = 10 flujos contra 10.0.0.9.
    more = [_flow(30 + i, src="10.0.11.0", dst="10.0.0.9", label="FuerzaBruta") for i in range(6)]
    assert _feed(agg, more) == []


# --- reloj por clave ---------------------------------------------------------------


def test_late_flows_not_dropped_by_other_keys():
    # Sesión real: 18 flujos DoS de A, luego hydra (B) 70 s más tarde, y después
    # los 5 flujos DoS restantes de A, atrasados. La actividad de B no los descarta.
    a, b = "192.168.50.200", "192.168.50.201"
    flows = [_flow(i * 0.01, src=a, dst="192.168.50.1", dport=8080, label="DoS")
             for i in range(18)]
    flows += [_flow(70 + i, src=b, dst="192.168.50.1", dport=2222, label="FuerzaBruta")
              for i in range(3)]
    flows += [_flow(0.5 + i * 0.01, src=a, dst="192.168.50.1", dport=8080, label="DoS")
              for i in range(5)]
    out = _feed(AlertAggregator(), flows)
    assert [(x["label"], x["role"], x["ip"], x["flows"]) for x in out] == [
        ("DoS", "origen", a, 20)]
    # El ts de la alerta es el reloj de su clave, no el de hydra.
    assert out[0]["ts"] == _flow(0.51)["ts"] >= out[0]["last_ts"]  # 20.º flujo: 0,51 s


SESSION3 = Path("/tmp/nidsdbg/session3.flows.jsonl")


@pytest.mark.skipif(not SESSION3.exists(), reason="sesión real no disponible")
def test_replay_real_session_detects_slowhttptest():
    with SESSION3.open() as fh:
        flows = [json.loads(line) for line in fh if line.strip()]
    out = replay_aggregation(flows)
    assert any(x["label"] == "DoS" and x["ip"] == "192.168.50.200" for x in out)


def test_memory_sweep_uses_late_margin():
    # Una clave PortScan (ventana 60 s) con un flujo en t=0; otra clase en otro
    # equipo hace avanzar el "ahora" global.
    def run(idle_until: float) -> list[dict]:
        agg = AlertAggregator()
        agg.add(_flow(0, src="10.0.12.1", dst="10.0.12.2"))
        agg.add(_flow(idle_until, src="10.0.13.1", dst="10.0.13.2", label="DoS"))
        # 19 flujos tardíos de la clave: si se conservó, suman 20 y avisa.
        return _feed(agg, [_flow(1 + i * 0.01, src="10.0.12.1", dst="10.0.12.2")
                           for i in range(19)])
    kept = run(60 + 100)
    assert len(kept) == 1 and kept[0]["flows"] == 20
    assert run(60 + 301) == []  # la clave se borró: el primer flujo ya no cuenta


# --- Identificadores (Fase 2): alert_id y flow_ids ---------------------------

def _idflow(t: float, n: int, **kw) -> dict:
    """Flujo con `flow_id` determinista para poder comprobar el enlace."""
    f = _flow(t, **kw)
    f["flow_id"] = f"flow-{n}"
    return f


def _ids(prefix: str = "alert"):
    """`id_factory` determinista: alert-0, alert-1, ..."""
    counter = iter(range(10_000))
    return lambda: f"{prefix}-{next(counter)}"


def test_default_id_factory_is_uuid4():
    agg = AlertAggregator(window_s=60, min_flows=2)
    out = _feed(agg, [_idflow(0, 0), _idflow(1, 1)])
    assert len(out) == 1
    assert uuid.UUID(out[0]["alert_id"]).version == 4
    assert str(uuid.UUID(out[0]["alert_id"])) == out[0]["alert_id"]


def test_fired_alert_has_alert_id_and_flow_ids():
    agg = AlertAggregator(id_factory=_ids())
    # Llegan desordenados: flow_ids debe ir en orden de ts, como _fire.
    flows = [_idflow(i * 0.5, i, dport=1000 + i) for i in range(20)]
    order = list(range(20))
    order[3], order[7] = order[7], order[3]
    fired, link = [], []
    for i in order:
        out, alert_id = agg.add_linked(flows[i])
        fired.extend(out)
        link.append(alert_id)
    assert len(fired) == 1
    a = fired[0]
    assert a["alert_id"] == "alert-0"
    assert a["flow_ids"] == [f"flow-{i}" for i in range(20)]
    assert link[:-1] == [None] * 19 and link[-1] == "alert-0"


def test_fired_alert_validates_against_contract():
    agg = AlertAggregator()
    flows = []
    for i in range(20):
        f = _flow(i * 0.5, dport=1000 + i)
        f["flow_id"] = str(uuid.uuid4())
        flows.append(f)
    out = _feed(agg, flows)
    assert len(out) == 1
    validate_record("alerts.jsonl", out[0])


def test_cooldown_flows_get_alert_id():
    agg = AlertAggregator(id_factory=_ids())
    fired = _feed(agg, [_idflow(i * 0.5, i) for i in range(20)])
    assert len(fired) == 1
    # Flujo 21 del mismo origen dentro de la ventana: cubierto por la alerta.
    assert agg.add_linked(_idflow(11, 20)) == ([], "alert-0")
    # También uno tardío (ts anterior a la alerta).
    assert agg.add_linked(_idflow(0.2, 21)) == ([], "alert-0")


def test_destination_cooldown_links_to_destination_alert():
    agg = AlertAggregator(window_s=60, min_flows=6, min_sources_dst=3, id_factory=_ids())
    flows = [_idflow(i, i, src=f"10.0.1.{i % 3}", label="DDoS") for i in range(6)]
    fired = _feed(agg, flows)
    assert len(fired) == 1 and fired[0]["role"] == "destino"
    assert fired[0]["alert_id"] == "alert-0"
    # Un origen nuevo contra la misma víctima: su origen no está en
    # enfriamiento, pero el destino sí.
    assert agg.add_linked(_idflow(7, 6, src="10.0.1.99", label="DDoS")) == ([], "alert-0")


def test_unrelated_flow_has_no_link():
    agg = AlertAggregator(id_factory=_ids())
    _feed(agg, [_idflow(i * 0.5, i) for i in range(20)])
    other = _idflow(11, 99, src="10.0.9.1", dst="10.0.9.2")
    assert agg.add_linked(other) == ([], None)
    # Otra clase desde el mismo origen tampoco está cubierta.
    assert agg.add_linked(_idflow(11, 100, label="DoS")) == ([], None)


def test_missing_flow_id_is_tolerated():
    agg = AlertAggregator(window_s=60, min_flows=4, id_factory=_ids())
    flows = [_flow(0), _idflow(1, 1), _flow(2), _idflow(3, 3)]
    fired = _feed(agg, flows)
    assert len(fired) == 1 and fired[0]["flows"] == 4
    assert fired[0]["flow_ids"] == ["flow-1", "flow-3"]
    assert agg.add_linked(_flow(4)) == ([], "alert-0")


def test_cooldown_link_released_by_sweep():
    agg = AlertAggregator(id_factory=_ids())
    _feed(agg, [_idflow(i * 0.5, i) for i in range(20)])
    assert agg.add_linked(_idflow(10, 20)) == ([], "alert-0")
    # Un flujo de otro equipo mucho después hace avanzar el "ahora" global:
    # el barrido libera ventanas, enfriamiento y su alert_id.
    other = _idflow(9.5 + 60 + 301, 21, src="10.0.9.1", dst="10.0.9.2")
    agg.add(other)
    # Solo quedan las dos claves de ese flujo; las del ataque son 0.
    assert agg.n_keys() == 2
    assert agg._cooldown_ids == {}
    # Un flujo tardío del atacante ya no queda enlazado a la alerta liberada.
    assert agg.add_linked(_idflow(10.5, 22)) == ([], None)
