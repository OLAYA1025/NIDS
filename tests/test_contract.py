"""Tests del contrato v1: esquemas JSON, ejemplos y validador."""

import json
import subprocess
import sys
from pathlib import Path

import jsonschema
import pytest
from jsonschema import Draft202012Validator

from nids.contract import (
    CONTRACT_DIR,
    FILES,
    SCHEMA_OF,
    load_schema,
    validate_file,
    validate_record,
)

REPO = Path(__file__).resolve().parent.parent
EXAMPLES = CONTRACT_DIR / "examples"

UUID_A = "3f2b8c1e-5d4a-4c6b-9e7f-1a2b3c4d5e6f"
UUID_B = "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d"
TS = "2026-12-03T18:20:05.123Z"

GOOD = {
    "alerts.jsonl": {
        "alert_id": UUID_A, "ts": TS, "type": "agregada", "label": "PortScan",
        "role": "origen", "ip": "192.168.50.23", "flows": 25, "confidence": 0.97,
        "first_ts": TS, "last_ts": TS, "dst_ports": [22, 80], "peers": 1,
        "flow_ids": [UUID_B],
    },
    "traffic.flows.jsonl": {
        "flow_id": UUID_A, "first_ts": TS, "last_ts": TS,
        "src_ip": "192.168.50.23", "src_port": 51000, "src_mac": "02:11:22:33:44:55",
        "dst_ip": "192.168.50.1", "dst_port": 53, "dst_mac": "02:aa:bb:cc:dd:ee",
        "protocol": 17, "ip_version": 4, "src2dst_bytes": 70, "dst2src_bytes": 120,
        "src2dst_packets": 1, "dst2src_packets": 1, "in_scope": True,
        "expiration": "inactividad",
    },
    "dns.jsonl": {
        "ts": TS, "client_ip": "192.168.50.23", "qname": "example.com", "qtype": "A",
        "answers": ["93.184.215.14"], "cached": False, "result": "respuesta",
    },
    "leases.jsonl": {
        "ts": TS, "event": "alta", "mac": "02:11:22:33:44:55", "ip": "192.168.50.23",
        "hostname": "portatil", "expires": TS,
    },
}


def test_schemas_are_valid_draft_2020_12():
    names = set(SCHEMA_OF.values())
    assert len(names) == 5
    for name in names:
        Draft202012Validator.check_schema(load_schema(name))


def test_every_contract_file_has_example():
    for filename in FILES.values():
        assert (EXAMPLES / filename).is_file(), filename


def test_examples_validate():
    for filename in FILES.values():
        assert validate_file(EXAMPLES / filename) > 0, filename


def test_good_records_validate():
    for filename, record in GOOD.items():
        validate_record(filename, record)


def _without(record: dict, key: str) -> dict:
    return {k: v for k, v in record.items() if k != key}


@pytest.mark.parametrize(
    ("filename", "record"),
    [
        ("alerts.jsonl", _without(GOOD["alerts.jsonl"], "alert_id")),
        ("alerts.jsonl", {**GOOD["alerts.jsonl"], "label": "Benigno"}),
        ("alerts.jsonl", {**GOOD["alerts.jsonl"], "ts": "2026-12-03T18:20:05.123"}),
        ("traffic.flows.jsonl", {**GOOD["traffic.flows.jsonl"], "expiration": "otra"}),
        ("dns.jsonl", {**GOOD["dns.jsonl"], "answers": ["no-ip"]}),
        ("leases.jsonl", {**GOOD["leases.jsonl"], "mac": "02:11:22:33:44:AA"}),
    ],
    ids=["sin_alert_id", "label_benigno", "ts_sin_z", "expiration_otra",
         "answers_no_ip", "mac_mayusculas"],
)
def test_validate_record_rejects_bad_records(filename: str, record: dict):
    with pytest.raises(jsonschema.ValidationError):
        validate_record(filename, record)


def test_validate_record_allows_extra_fields():
    for filename, record in GOOD.items():
        validate_record(filename, {**record, "campo_nuevo": 1})


def _write_jsonl(path: Path, records: list[dict]) -> None:
    path.write_text("".join(json.dumps(r) + "\n" for r in records))


def test_validate_file_reports_line_number(tmp_path: Path):
    path = tmp_path / "dns.jsonl"
    _write_jsonl(path, [GOOD["dns.jsonl"], {**GOOD["dns.jsonl"], "cached": "no"}])
    with pytest.raises(ValueError, match=r"dns\.jsonl:2:"):
        validate_file(path)


def test_validate_file_reports_bad_json(tmp_path: Path):
    path = tmp_path / "dns.jsonl"
    path.write_text(json.dumps(GOOD["dns.jsonl"]) + "\n{no es json\n")
    with pytest.raises(ValueError, match=r"dns\.jsonl:2:"):
        validate_file(path)


def _cli(*args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, "-m", "nids.contract", *args],
        capture_output=True, text=True, timeout=30,
    )


def test_cli_check_ok_and_failure(tmp_path: Path):
    _write_jsonl(tmp_path / "dns.jsonl", [GOOD["dns.jsonl"]] * 2)
    _write_jsonl(tmp_path / "leases.jsonl", [GOOD["leases.jsonl"]])
    r = _cli("check", str(tmp_path))
    assert r.returncode == 0, r.stderr
    assert "dns.jsonl: 2 líneas OK" in r.stdout
    assert "leases.jsonl: 1 líneas OK" in r.stdout

    _write_jsonl(tmp_path / "leases.jsonl", [{**GOOD["leases.jsonl"], "event": "x"}])
    r = _cli("check", str(tmp_path))
    assert r.returncode == 1
    assert "dns.jsonl: 2 líneas OK" in r.stdout
    assert "leases.jsonl:1:" in r.stderr


def test_examples_not_gitignored():
    r = subprocess.run(
        ["git", "check-ignore", "--no-index", "contract/v1/examples/alerts.jsonl"],
        cwd=REPO, capture_output=True, text=True,
    )
    assert r.returncode == 1


def test_real_data_ignored_anywhere_but_examples_kept():
    # Un --out-dir fuera de data/live/ no deja tráfico ni DNS reales listos para `git add .`.
    for name in ("traffic.flows.jsonl", "dns.jsonl", "leases.jsonl"):
        ignored = subprocess.run(["git", "check-ignore", "--no-index", f"salida/{name}"],
                                 cwd=REPO, capture_output=True, text=True)
        assert ignored.returncode == 0, name
        kept = subprocess.run(["git", "check-ignore", "--no-index",
                               f"contract/v1/examples/{name}"],
                              cwd=REPO, capture_output=True, text=True)
        assert kept.returncode == 1, name
