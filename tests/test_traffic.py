"""Tests de nids.traffic: una línea de traffic.flows.jsonl por flujo."""

import json

import pytest

from nids.contract import FILES, validate_record
from nids.traffic import traffic_record

FLOW_ID = "3f2b8c1e-5d4a-4c6b-9e7f-1a2b3c4d5e6f"


def _row(**over):
    row = {
        "src_ip": "192.168.50.10", "src_port": 40000, "src_mac": "02:00:00:00:00:01",
        "dst_ip": "192.168.50.20", "dst_port": 80, "dst_mac": "02:00:00:00:00:02",
        "protocol": 6, "ip_version": 4,
        "src2dst_bytes": 288, "dst2src_bytes": 185,
        "src2dst_packets": 5, "dst2src_packets": 3,
        "bidirectional_first_seen_ms": 1_700_000_000_010,
        "bidirectional_last_seen_ms": 1_700_000_000_080,
        "expiration_id": 0,
        # Columnas de features: no deben pasar al registro.
        "bidirectional_packets": 8, "src2dst_mean_ps": 57.6,
    }
    row.update(over)
    return row


def test_traffic_record_fields_match_schema():
    rec = traffic_record(_row(), FLOW_ID, True)
    validate_record(FILES["traffic"], rec)
    json.dumps(rec)  # serializable tal cual
    assert rec["flow_id"] == FLOW_ID and rec["in_scope"] is True
    assert rec["first_ts"] == "2023-11-14T22:13:20.010Z"
    assert rec["last_ts"] == "2023-11-14T22:13:20.080Z"
    assert (rec["src_ip"], rec["src_port"], rec["dst_ip"], rec["dst_port"]) == (
        "192.168.50.10", 40000, "192.168.50.20", 80)
    assert rec["src2dst_bytes"] == 288 and rec["dst2src_packets"] == 3
    assert "bidirectional_packets" not in rec and "src2dst_mean_ps" not in rec
    # ICMP: puertos None o NaN -> 0; fuera de alcance -> in_scope False.
    icmp = traffic_record(_row(protocol=1, src_port=None, dst_port=float("nan")), FLOW_ID, False)
    validate_record(FILES["traffic"], icmp)
    assert icmp["src_port"] == 0 and icmp["dst_port"] == 0 and icmp["in_scope"] is False


def test_traffic_record_swaps_bytes_packets_and_macs():
    # Fila con el servidor primero (nfstream vio antes la respuesta).
    row = _row(src_ip="192.168.50.20", src_port=80, src_mac="02:00:00:00:00:02",
               dst_ip="192.168.50.10", dst_port=40000, dst_mac="02:00:00:00:00:01",
               src2dst_bytes=185, dst2src_bytes=288, src2dst_packets=3, dst2src_packets=5)
    before = dict(row)
    rec = traffic_record(row, FLOW_ID, True)
    validate_record(FILES["traffic"], rec)
    assert row == before  # la fila (las features) no cambia
    assert (rec["src_ip"], rec["src_port"], rec["src_mac"]) == (
        "192.168.50.10", 40000, "02:00:00:00:00:01")
    assert (rec["dst_ip"], rec["dst_port"], rec["dst_mac"]) == (
        "192.168.50.20", 80, "02:00:00:00:00:02")
    assert rec["src2dst_bytes"] == 288 and rec["dst2src_bytes"] == 185
    assert rec["src2dst_packets"] == 5 and rec["dst2src_packets"] == 3


@pytest.mark.parametrize("exp_id, expected", [(0, "inactividad"), (1, "corte"), (-1, "fin")])
def test_traffic_record_expiration_mapping(exp_id, expected):
    rec = traffic_record(_row(expiration_id=exp_id), FLOW_ID, True)
    assert rec["expiration"] == expected
    validate_record(FILES["traffic"], rec)
