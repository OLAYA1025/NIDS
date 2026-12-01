import numpy as np
import pandas as pd

from nids.train import class_count_table, split_train_val

DAY_MS = 86_400_000


def _benign_day(day: str, offset_ms: int, n: int = 200) -> pd.DataFrame:
    return pd.DataFrame(
        {
            "bidirectional_first_seen_ms": offset_ms + np.arange(n, dtype=np.int64) * 10_000,
            "label": "Benigno",
            "day": day,
        }
    )


def test_validation_split_is_per_day():
    # El viernes empieza 4 días después del lunes: un corte único sobre la
    # línea de tiempo concatenada dejaría toda la validación en el viernes.
    train_all = pd.concat(
        [_benign_day("monday", 0), _benign_day("friday", 4 * DAY_MS)], ignore_index=True
    )
    train, val = split_train_val(train_all, train_frac=0.85, gap_s=120)
    assert set(val["day"]) == {"monday", "friday"}
    assert set(train["day"]) == {"monday", "friday"}
    # Dentro de cada día, la validación es posterior al train (corte temporal).
    for day in ("monday", "friday"):
        t_tr = train.loc[train["day"] == day, "bidirectional_first_seen_ms"]
        t_va = val.loc[val["day"] == day, "bidirectional_first_seen_ms"]
        assert t_tr.max() < t_va.min()


def test_validation_split_without_day_column_falls_back_to_single_split():
    df = _benign_day("monday", 0).drop(columns="day")
    train, val = split_train_val(df, train_frac=0.85, gap_s=120)
    assert len(train) > 0 and len(val) > 0


def test_class_count_table_lists_every_class_and_split():
    tr = pd.DataFrame({"label": ["Benigno", "Benigno", "DoS"]})
    va = pd.DataFrame({"label": ["Benigno"]})
    te = pd.DataFrame({"label": ["DoS", "PortScan"]})
    text = class_count_table(tr, va, te)
    lines = text.splitlines()
    assert "train" in lines[0] and "val" in lines[0] and "test" in lines[0]
    by_class = {ln.split()[0]: ln.split()[1:] for ln in lines[1:]}
    assert by_class["Benigno"] == ["2", "1", "0"]
    assert by_class["DoS"] == ["1", "0", "1"]
    assert by_class["PortScan"] == ["0", "0", "1"]
    assert by_class["FuerzaBruta"] == ["0", "0", "0"]
    assert by_class["DDoS"] == ["0", "0", "0"]


def test_split_train_val_uses_split_group():
    ftp = pd.DataFrame({"bidirectional_first_seen_ms": np.arange(100, dtype=np.int64) * 10_000, "attack": "FTP"})
    ssh = pd.DataFrame(
        {"bidirectional_first_seen_ms": 5_000_000 + np.arange(100, dtype=np.int64) * 10_000, "attack": "SSH"}
    )
    df = pd.concat([ftp, ssh], ignore_index=True).assign(label="FuerzaBruta", day="tuesday")
    df["split_group"] = df["label"] + "|" + df["attack"]
    train, val = split_train_val(df, train_frac=0.85, gap_s=30)
    assert set(train["attack"]) == {"FTP", "SSH"}
    assert set(val["attack"]) == {"FTP", "SSH"}


def test_attack_count_table_lists_tools_per_split():
    from nids.train import attack_count_table

    tr = pd.DataFrame({"attack": ["FTP-Patator", "FTP-Patator", "SSH-Patator", ""]})
    va = pd.DataFrame({"attack": ["SSH-Patator"]})
    te = pd.DataFrame({"attack": ["FTP-Patator", ""]})
    lines = attack_count_table(tr, va, te).splitlines()
    assert "train" in lines[0] and "val" in lines[0] and "test" in lines[0]
    rows = {ln.split()[0]: ln.split()[1:] for ln in lines[1:]}
    assert rows == {"FTP-Patator": ["2", "0", "1"], "SSH-Patator": ["1", "1", "0"]}


def test_train_cli_missing_schedule_fails_clearly(tmp_path, capsys):
    from nids.train import main

    _benign_day("monday", 0).drop(columns="day").to_parquet(tmp_path / "monday.parquet", index=False)
    missing = tmp_path / "no_existe.yaml"
    rc = main(["--processed", str(tmp_path), "--days", "monday", "--out", str(tmp_path / "out"),
               "--schedule", str(missing)])
    assert rc == 1
    err = capsys.readouterr().err
    assert str(missing) in err and "calendario" in err
    assert not (tmp_path / "out").exists()
