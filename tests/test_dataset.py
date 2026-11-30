from datetime import datetime, timezone
from pathlib import Path

import numpy as np
import pandas as pd
import pyarrow.parquet as pq
import pytest

from conftest import SCANNER, SERVER
from nids.config import feature_columns
from nids.dataset import EXTRA_COLUMNS, build_day, load_splits, main, temporal_split
from nids.features import extract_flows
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
        parts.append(pd.DataFrame({"bidirectional_first_seen_ms": t, "label": label, "x": rng.random(n)}))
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
