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


def _ps_day(seed: int, n: int = 150) -> pd.DataFrame:
    """Día sintético; la mitad de los flujos DoS llevan super-paquetes (>1514)."""
    from nids.config import feature_columns

    rng = np.random.default_rng(seed)
    cols = feature_columns(use_dst_port=True)
    parts = []
    for k, label in enumerate(["Benigno", "PortScan", "DoS"]):
        df = pd.DataFrame(rng.normal(k * 5.0, 1.0, (n, len(cols))), columns=cols)
        if label == "DoS":
            df.loc[df.index % 2 == 0, "bidirectional_max_ps"] = 9000.0
        df["bidirectional_first_seen_ms"] = np.sort(rng.integers(0, 3_600_000, size=n))
        df["label"] = label
        df["src_ip"] = "192.168.10.3"
        df["dst_ip"] = "192.168.10.50"
        parts.append(df)
    return pd.concat(parts, ignore_index=True)


def _run_cli(tmp_path, *extra):
    from nids.train import main

    processed = tmp_path / "processed"
    processed.mkdir(exist_ok=True)
    _ps_day(0).to_parquet(processed / "monday.parquet", index=False)
    out = tmp_path / "artifacts"
    rc = main([
        "--processed", str(processed), "--days", "monday", "--out", str(out),
        "--epochs", "1", "--seed", "0", "--models", "rf", "residual_mlp", *extra,
    ])
    assert rc == 0
    return out


def test_train_cli_cap_packet_size_writes_cap_files(tmp_path):
    import json

    from nids.models import load_artifact

    out = _run_cli(tmp_path, "--cap-packet-size", "--use-dst-port")
    names = {p.name for p in out.iterdir()}
    assert {"best_dstport_cap.pt", "report_rf_dstport_cap.json",
            "report_residual_mlp_dstport_cap.json", "report_comparison_dstport_cap.md"} <= names
    art = load_artifact(str(out / "best_dstport_cap.pt"))
    assert art.cap_ps is True and art.use_dst_port is True
    rf = json.loads((out / "report_rf_dstport_cap.json").read_text())
    assert rf["cap_packet_size"] is True
    assert "cap_packet_size=True" in (out / "report_comparison_dstport_cap.md").read_text()


def test_train_cli_without_cap_keeps_old_names(tmp_path):
    from nids.models import load_artifact

    out = _run_cli(tmp_path)
    assert (out / "best.pt").exists() and (out / "report_comparison.md").exists()
    assert not any("_cap" in p.name for p in out.iterdir())
    assert load_artifact(str(out / "best.pt")).cap_ps is False
    assert "cap_packet_size=False" in (out / "report_comparison.md").read_text()


def test_report_has_parity_section(tmp_path):
    import json

    out = _run_cli(tmp_path, "--cap-packet-size")
    rf = json.loads((out / "report_rf_cap.json").read_text())
    sub = rf["test_sin_superpaquetes"]
    assert {"macro_f1", "per_class", "confusion", "n"} <= set(sub)
    # El subconjunto se calcula con el test ORIGINAL (sin tope): excluye los
    # flujos DoS con super-paquetes aunque el tope los haya dejado en 1514.
    assert 0 < sub["n"] < sum(sum(row) for row in rf["confusion"])
    assert sum(sum(row) for row in sub["confusion"]) == sub["n"]
    text = (out / "report_comparison_cap.md").read_text()
    assert "Test sin super-paquetes (paridad con la captura en vivo)" in text
    section = text.split("Test sin super-paquetes (paridad con la captura en vivo)")[1]
    assert "rf" in section and "residual_mlp" in section and "recall DoS" in section


def test_train_cli_augment_latency_writes_lat_files(tmp_path):
    import json

    from nids.models import load_artifact

    out = _run_cli(tmp_path, "--use-dst-port", "--cap-packet-size", "--augment-latency")
    names = {p.name for p in out.iterdir()}
    assert {"best_dstport_cap_lat.pt", "report_rf_dstport_cap_lat.json",
            "report_residual_mlp_dstport_cap_lat.json", "report_comparison_dstport_cap_lat.md"} <= names
    load_artifact(str(out / "best_dstport_cap_lat.pt"))
    rf = json.loads((out / "report_rf_dstport_cap_lat.json").read_text())
    assert rf["augment_latency"] is True
    assert "augment_latency=True" in (out / "report_comparison_dstport_cap_lat.md").read_text()


def test_train_cli_without_augment_reports_false(tmp_path):
    import json

    out = _run_cli(tmp_path)
    assert not any("_lat" in p.name for p in out.iterdir())
    assert json.loads((out / "report_rf.json").read_text())["augment_latency"] is False
    assert "augment_latency=False" in (out / "report_comparison.md").read_text()


def test_train_cli_augment_latency_changes_rf_train_only(tmp_path, monkeypatch):
    import nids.train as train_mod

    calls = []
    real = train_mod.augment_latency

    def spy(X, cols, rng, *a, **k):
        calls.append(len(X))
        return real(X, cols, rng, *a, **k)

    monkeypatch.setattr(train_mod, "augment_latency", spy)
    _run_cli(tmp_path, "--augment-latency")
    # RF: una sola copia aumentada; red: una por época (1 época). Mismo tamaño (train).
    assert len(calls) == 2 and calls[0] == calls[1]


def test_report_has_full_run_record(tmp_path):
    import json

    out = _run_cli(tmp_path, "--cap-packet-size")
    classes = {"Benigno", "PortScan", "DoS", "DDoS", "FuerzaBruta"}
    rf = json.loads((out / "report_rf_cap.json").read_text())
    mlp = json.loads((out / "report_residual_mlp_cap.json").read_text())
    for rep in (rf, mlp):
        assert rep["seed"] == 0 and rep["epochs"] == 1
        assert rep["max_rows_per_class"] is None and rep["days"] == ["monday"]
        assert rep["git_commit"] is None or isinstance(rep["git_commit"], str)
        assert isinstance(rep["train_seconds"], float) and rep["train_seconds"] >= 0
        for k in ("n_train", "n_val", "n_test"):
            assert set(rep[k]) == classes and all(isinstance(v, int) for v in rep[k].values())
        assert rep["n_test"]["DoS"] > 0 and rep["n_val"]["DoS"] > 0
        assert {"macro_f1", "per_class", "confusion"} <= set(rep["val"])
        assert sum(sum(r) for r in rep["val"]["confusion"]) == sum(rep["n_val"].values())
    assert rf["n_params"] is None
    assert isinstance(mlp["n_params"], int) and mlp["n_params"] > 0
    assert {"val_loss", "epoch_seconds"} <= set(mlp["history"][0])


def test_val_sin_superpaquetes_counts_original_flows(tmp_path):
    import json

    for extra in ((), ("--cap-packet-size",)):
        sub_dir = tmp_path / ("cap" if extra else "nocap")
        sub_dir.mkdir()
        out = _run_cli(sub_dir, *extra)
        sfx = "_cap" if extra else ""
        rep = json.loads((out / f"report_rf{sfx}.json").read_text())
        sub, n_val = rep["val_sin_superpaquetes"], sum(rep["n_val"].values())
        # Los DoS con super-paquetes quedan fuera aunque el tope los deje en 1514.
        assert 0 < sub["n"] < n_val
        assert sum(sum(r) for r in sub["confusion"]) == sub["n"]
        assert {"macro_f1", "per_class", "confusion"} <= set(sub)
        # Mitad de los DoS tienen super-paquetes: se excluye algo de DoS, no de las demas.
        assert sub["per_class"]["DoS"]["support"] < rep["val"]["per_class"]["DoS"]["support"]
        assert sub["per_class"]["PortScan"]["support"] == rep["val"]["per_class"]["PortScan"]["support"]


def test_comparison_has_val_parity_table(tmp_path):
    out = _run_cli(tmp_path, "--cap-packet-size")
    text = (out / "report_comparison_cap.md").read_text()
    assert "## Test sin super-paquetes (paridad con la captura en vivo)" in text
    assert "## Validación sin super-paquetes" in text
    section = text.split("## Validación sin super-paquetes")[1]
    assert "Flujos de validación con `bidirectional_max_ps <= 1514`" in section
    assert "rf" in section and "residual_mlp" in section and "recall DoS" in section


def test_ablation_sin_residual_writes_abl_names(tmp_path):
    import json

    from nids.models import load_artifact

    out = _run_cli(tmp_path, "--cap-packet-size", "--ablation", "sin_residual")
    names = {p.name for p in out.iterdir()}
    assert {"best_cap_abl-sin_residual.pt", "report_rf_cap_abl-sin_residual.json",
            "report_residual_mlp_cap_abl-sin_residual.json",
            "report_comparison_cap_abl-sin_residual.md"} <= names
    rep = json.loads((out / "report_residual_mlp_cap_abl-sin_residual.json").read_text())
    assert rep["ablation"] == "sin_residual"
    assert load_artifact(str(out / "best_cap_abl-sin_residual.pt")).model.init_kwargs["residual"] is False


def test_ablation_sin_dropout_and_sin_batchnorm_build_the_net(tmp_path):
    import json

    from nids.models import load_artifact

    out = _run_cli(tmp_path, "--ablation", "sin_dropout")
    assert load_artifact(str(out / "best_abl-sin_dropout.pt")).model.init_kwargs["dropout"] == 0.0
    (tmp_path / "bn").mkdir()
    out = _run_cli(tmp_path / "bn", "--ablation", "sin_batchnorm")
    assert load_artifact(str(out / "best_abl-sin_batchnorm.pt")).model.init_kwargs["batchnorm"] is False
    rep = json.loads((out / "report_rf_abl-sin_batchnorm.json").read_text())
    assert rep["ablation"] == "sin_batchnorm"


def test_no_ablation_keeps_names_and_reports_defaults(tmp_path):
    import json

    out = _run_cli(tmp_path)
    assert not any("abl" in p.name for p in out.iterdir())
    rep = json.loads((out / "report_residual_mlp.json").read_text())
    assert rep["ablation"] == "ninguna"
    assert rep["lr"] == 1e-3 and rep["weight_decay"] == 1e-4
    assert rep["device"] in ("cpu", "cuda")
    rf = json.loads((out / "report_rf.json").read_text())
    assert rf["lr"] is None and rf["weight_decay"] is None and rf["device"] is None


def test_lr_and_weight_decay_options_reach_report(tmp_path):
    import json

    out = _run_cli(tmp_path, "--lr", "0.01", "--weight-decay", "0.001", "--device", "cpu")
    rep = json.loads((out / "report_residual_mlp.json").read_text())
    assert rep["lr"] == 0.01 and rep["weight_decay"] == 0.001 and rep["device"] == "cpu"
    assert (out / "report_residual_mlp.json").exists() and not any("abl" in p.name for p in out.iterdir())
