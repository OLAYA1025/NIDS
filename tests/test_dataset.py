from datetime import datetime, timezone
from zoneinfo import ZoneInfo
from pathlib import Path

import numpy as np
import pandas as pd
import pyarrow.parquet as pq
import pytest

from conftest import SCANNER, SERVER
from nids.config import feature_columns
from nids.dataset import EXTRA_COLUMNS, build_day, load_splits, main, temporal_split
from nids.features import extract_flows, in_scope
from nids.labeling import EXCLUDE_LABEL, AttackWindow

TZ = "America/Moncton"
REAL_SCHEDULE = Path(__file__).resolve().parents[1] / "data" / "attack_schedule.yaml"
GAP_S = 120
GAP_MS = GAP_S * 1000
EXPECTED_COLUMNS = feature_columns(use_dst_port=True) + EXTRA_COLUMNS + ["label"]


def _synthetic(labels_counts: dict[str, int], seed: int = 0) -> pd.DataFrame:
    """Flujos con tiempos aleatorios (en ms) en una hora, varias clases."""
    rng = np.random.default_rng(seed)
    parts = []
    for label, n in labels_counts.items():
        t = rng.integers(0, 3_600_000, size=n)
        parts.append(pd.DataFrame({"bidirectional_first_seen_ms": t, "label": label, "x": rng.random(n),
                                   "protocol": 6, "dst_ip": "192.168.10.50"}))
    return pd.concat(parts, ignore_index=True).sample(frac=1, random_state=seed).reset_index(drop=True)


# --- temporal_split ---------------------------------------------------------


def test_temporal_split_has_no_overlap_and_respects_gap():
    df = _synthetic({"Benigno": 500, "DoS": 200})
    train, test = temporal_split(df, train_frac=0.7, gap_s=GAP_S)
    assert set(train.index).isdisjoint(test.index)
    assert len(train) + len(test) <= len(df)
    for label in df["label"].unique():
        tr = train[train["label"] == label]["bidirectional_first_seen_ms"]
        te = test[test["label"] == label]["bidirectional_first_seen_ms"]
        assert te.min() - tr.max() >= GAP_MS


def test_temporal_split_train_precedes_test():
    df = _synthetic({"Benigno": 300, "PortScan": 100}, seed=1)
    train, test = temporal_split(df, train_frac=0.7, gap_s=0)
    for label in df["label"].unique():
        tr = train[train["label"] == label]["bidirectional_first_seen_ms"]
        te = test[test["label"] == label]["bidirectional_first_seen_ms"]
        assert tr.max() < te.min()
        # aproximadamente train_frac de los flujos va a train (sin hueco)
        assert abs(len(tr) / (len(tr) + len(te)) - 0.7) < 0.05


def test_temporal_split_every_class_in_both_sides():
    # Clases en franjas de tiempo distintas: un único corte por día dejaría
    # unas clases solo en train y otras solo en test.
    parts = []
    for i, label in enumerate(["Benigno", "PortScan", "DoS", "DDoS", "FuerzaBruta"]):
        t = i * 10_000_000 + np.arange(100) * 10_000  # 100 flujos, uno cada 10 s
        parts.append(pd.DataFrame({"bidirectional_first_seen_ms": t, "label": label}))
    df = pd.concat(parts, ignore_index=True)
    train, test = temporal_split(df, train_frac=0.7, gap_s=30)
    labels = set(df["label"])
    assert set(train["label"]) == labels
    assert set(test["label"]) == labels


def test_temporal_split_drops_gap_flows_and_keeps_columns():
    t = np.arange(100) * 10_000  # uno cada 10 s
    df = pd.DataFrame({"bidirectional_first_seen_ms": t, "label": "DoS", "x": np.arange(100)})
    train, test = temporal_split(df, train_frac=0.7, gap_s=30)
    # corte en el flujo 70 (t=700 s); hueco [670 s, 700 s): flujos 67, 68, 69
    assert len(test) == 30 and test["x"].min() == 70
    assert len(train) == 67 and train["x"].max() == 66
    assert list(train.columns) == list(df.columns)
    assert list(test.columns) == list(df.columns)


def test_temporal_split_tiny_groups_go_to_train():
    df = pd.DataFrame({"bidirectional_first_seen_ms": [0, 1_000_000, 5], "label": ["Benigno", "Benigno", "DDoS"]})
    train, test = temporal_split(df, train_frac=0.7, gap_s=GAP_S)
    assert "DDoS" in set(train["label"])
    assert "DDoS" not in set(test["label"])


# --- build_day ----------------------------------------------------------------


def test_build_day_writes_parquet_with_label_column(tiny_pcap, tmp_path):
    out = tmp_path / "tiny.parquet"
    build_day(tiny_pcap, [], str(out), TZ)
    df = pd.read_parquet(out)
    assert list(df.columns) == EXPECTED_COLUMNS
    assert len(df) == len(extract_flows(tiny_pcap))
    assert set(df["label"]) == {"Benigno"}


def test_build_day_drops_excluded_flows_across_chunks(tiny_pcap, tmp_path):
    start = datetime(2023, 1, 1, tzinfo=timezone.utc)
    end = datetime(2024, 1, 1, tzinfo=timezone.utc)
    schedule = [AttackWindow(EXCLUDE_LABEL, SCANNER, SERVER, start, end)]
    out = tmp_path / "excl.parquet"
    build_day(tiny_pcap, schedule, str(out), TZ, chunk_size=4)
    df = pd.read_parquet(out)
    assert len(df) == len(extract_flows(tiny_pcap)) - 20  # los 20 SYN del escáner
    assert SCANNER not in set(df["src_ip"])
    assert EXCLUDE_LABEL not in set(df["label"])
    assert pq.ParquetFile(out).metadata.num_row_groups > 1


def test_build_day_empty_pcap_writes_empty_file_with_schema(empty_pcap, tmp_path):
    out = tmp_path / "empty.parquet"
    build_day(empty_pcap, [], str(out), TZ)
    df = pd.read_parquet(out)
    assert len(df) == 0
    assert list(df.columns) == EXPECTED_COLUMNS


# --- load_splits ----------------------------------------------------------------


def test_load_splits_reads_days_and_adds_day_column(tmp_path):
    for i, day in enumerate(["monday", "tuesday"]):
        df = _synthetic({"Benigno": 200, "FuerzaBruta": 50}, seed=i)
        df.to_parquet(tmp_path / f"{day}.parquet", index=False)
    train, test = load_splits(str(tmp_path), ["monday", "tuesday"], train_frac=0.7, gap_s=GAP_S)
    assert set(train["day"]) == {"monday", "tuesday"}
    assert set(test["day"]) == {"monday", "tuesday"}
    for day in ("monday", "tuesday"):
        for label in ("Benigno", "FuerzaBruta"):
            tr = train[(train["day"] == day) & (train["label"] == label)]["bidirectional_first_seen_ms"]
            te = test[(test["day"] == day) & (test["label"] == label)]["bidirectional_first_seen_ms"]
            assert te.min() - tr.max() >= GAP_MS


# --- CLI ------------------------------------------------------------------------


def test_cli_build_and_stats(tiny_pcap, tmp_path, capsys):
    out_dir = tmp_path / "processed"
    rc = main(["build", "--day", "monday", "--pcap", tiny_pcap, "--out", str(out_dir), "--schedule", str(REAL_SCHEDULE)])
    assert rc == 0
    assert (out_dir / "monday.parquet").exists()
    text = capsys.readouterr().out
    assert "Benigno" in text
    assert "UTC" in text and "America/Moncton" in text
    # tiny pcap empieza en epoch 1_700_000_000 = 2023-11-14 22:13:20 UTC
    assert "2023-11-14 22:13" in text

    rc = main(["stats", "--day", "monday", "--out", str(out_dir)])
    assert rc == 0
    assert "Benigno" in capsys.readouterr().out


def test_cli_build_missing_pcap_fails(tmp_path, capsys):
    rc = main(["build", "--day", "tuesday", "--raw", str(tmp_path), "--out", str(tmp_path / "p")])
    assert rc != 0
    assert "Tuesday-WorkingHours.pcap" in capsys.readouterr().err


def test_cli_rejects_unknown_day():
    with pytest.raises(SystemExit):
        main(["build", "--day", "thursday"])


# --- separación por herramienta --------------------------------------------------


def test_temporal_split_by_group_puts_every_tool_on_both_sides():
    # Dos herramientas con la misma etiqueta en franjas distintas: un corte por
    # etiqueta deja la primera solo en train y la segunda solo en test.
    ftp = pd.DataFrame({"bidirectional_first_seen_ms": np.arange(100) * 10_000, "tool": "FTP"})
    ssh = pd.DataFrame({"bidirectional_first_seen_ms": 5_000_000 + np.arange(100) * 10_000, "tool": "SSH"})
    df = pd.concat([ftp, ssh], ignore_index=True).assign(label="FuerzaBruta")
    df["split_group"] = df["label"] + "|" + df["tool"]

    train, test = temporal_split(df, train_frac=0.5, gap_s=30)
    assert set(train["tool"]) == {"FTP"} and set(test["tool"]) == {"SSH"}  # comportamiento antiguo

    train, test = temporal_split(df, train_frac=0.7, gap_s=30, group_col="split_group")
    assert set(train["tool"]) == {"FTP", "SSH"}
    assert set(test["tool"]) == {"FTP", "SSH"}
    for tool in ("FTP", "SSH"):
        tr = train.loc[train["tool"] == tool, "bidirectional_first_seen_ms"]
        te = test.loc[test["tool"] == tool, "bidirectional_first_seen_ms"]
        assert te.min() - tr.max() >= 30_000


def _tool_day(tmp_path) -> list:
    """Martes sintético: FTP-Patator y SSH-Patator (FuerzaBruta) y benigno."""
    adt = ZoneInfo(TZ)
    atk, vic = "172.16.0.1", "192.168.10.50"
    ftp0 = int(datetime(2017, 7, 4, 9, 30, tzinfo=adt).timestamp() * 1000)
    ssh0 = int(datetime(2017, 7, 4, 14, 0, tzinfo=adt).timestamp() * 1000)
    n = 100
    step = np.arange(n, dtype=np.int64) * 10_000
    df = pd.DataFrame(
        {
            "src_ip": [atk] * (2 * n) + ["192.168.10.3"] * n,
            "dst_ip": [vic] * (2 * n) + ["8.8.8.8"] * n,
            "bidirectional_first_seen_ms": np.concatenate([ftp0 + step, ssh0 + step, ftp0 + step * 3]),
            "label": ["FuerzaBruta"] * (2 * n) + ["Benigno"] * n,
            "protocol": 6,
        }
    )
    df.to_parquet(tmp_path / "tuesday.parquet", index=False)
    return [
        AttackWindow("FuerzaBruta", atk, vic, datetime(2017, 7, 4, 9, 17, tzinfo=adt),
                     datetime(2017, 7, 4, 10, 30, tzinfo=adt), "FTP-Patator"),
        AttackWindow("FuerzaBruta", atk, vic, datetime(2017, 7, 4, 14, 0, tzinfo=adt),
                     datetime(2017, 7, 4, 15, 0, tzinfo=adt), "SSH-Patator"),
    ]


def test_load_splits_with_schedule_adds_attack_columns(tmp_path):
    sched = _tool_day(tmp_path)
    train, test = load_splits(str(tmp_path), ["tuesday"], train_frac=0.7, gap_s=30, schedule=sched)
    for part in (train, test):
        assert {"attack", "split_group", "day"} <= set(part.columns)
        assert set(part["attack"]) == {"FTP-Patator", "SSH-Patator", ""}
        assert set(part.loc[part["label"] == "Benigno", "attack"]) == {""}
        assert (part["split_group"] == part["label"] + "|" + part["attack"]).all()


def test_load_splits_without_schedule_keeps_old_behavior(tmp_path):
    _tool_day(tmp_path)
    train, test = load_splits(str(tmp_path), ["tuesday"], train_frac=0.7, gap_s=30)
    assert "attack" not in train.columns and "split_group" not in train.columns
    expected_tr, expected_te = temporal_split(pd.read_parquet(tmp_path / "tuesday.parquet"), 0.7, 30)
    assert len(train) == len(expected_tr) and len(test) == len(expected_te)


def test_load_splits_applies_scope_filter(tmp_path):
    df = _synthetic({"Benigno": 200, "FuerzaBruta": 50}, seed=3)
    out = np.arange(len(df)) % 10 == 0  # 1 de cada 10 fuera de alcance
    kinds = np.arange(len(df)) % 3
    df.loc[out & (kinds == 0), "dst_ip"] = "224.0.0.251"
    df.loc[out & (kinds == 1), "dst_ip"] = "255.255.255.255"
    df.loc[out & (kinds == 2), "protocol"] = 2
    df.to_parquet(tmp_path / "monday.parquet", index=False)
    train, test = load_splits(str(tmp_path), ["monday"], train_frac=0.7, gap_s=GAP_S)
    for part in (train, test):
        assert len(part) > 0
        assert in_scope(part).all()
        assert not part["dst_ip"].isin(["224.0.0.251", "255.255.255.255"]).any()
        assert (part["protocol"] != 2).all()
    # El filtro va antes de separar: igual que separar el día ya filtrado.
    exp_tr, exp_te = temporal_split(df[in_scope(df)], 0.7, GAP_S)
    assert len(train) == len(exp_tr) and len(test) == len(exp_te)
    # Sin filtro se conservan.
    raw_tr, raw_te = load_splits(str(tmp_path), ["monday"], train_frac=0.7, gap_s=GAP_S,
                                 scope_filter=False)
    assert len(raw_tr) + len(raw_te) > len(train) + len(test)
    assert (raw_tr["protocol"] == 2).any() or (raw_te["protocol"] == 2).any()
