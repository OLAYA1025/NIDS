import json
import warnings

import numpy as np
import pandas as pd
import pytest
import torch
from sklearn.ensemble import RandomForestClassifier

from nids.config import CLASSES, feature_columns
from nids.models import (
    CNN1D,
    ResidualMLP,
    load_artifact,
    preprocess,
    save_artifact,
    train_model,
    train_random_forest,
)

N_CLASSES = len(CLASSES)


def _toy(n_per_class: int = 60, n_features: int = 8, seed: int = 0):
    """Datos separables: cada clase es una nube alrededor de su propio centro."""
    rng = np.random.default_rng(seed)
    centers = rng.normal(0, 10, (N_CLASSES, n_features))
    X = np.vstack([rng.normal(centers[k], 0.5, (n_per_class, n_features)) for k in range(N_CLASSES)])
    y = np.repeat(np.arange(N_CLASSES), n_per_class)
    perm = rng.permutation(len(y))
    return X[perm].astype(np.float32), y[perm].astype(np.int64)


def _trained_small_mlp(n_features: int):
    X, y = _toy(n_features=n_features)
    torch.manual_seed(0)
    model = ResidualMLP(n_features, N_CLASSES, width=16, n_blocks=1)
    out = train_model(model, X, y, X, y, epochs=3, batch_size=64, seed=0)
    return model, out, X


# --- Random Forest (movido desde test_evaluate.py) -----------------------------


def test_train_random_forest_fits_string_labels():
    rng = np.random.default_rng(0)
    X = np.vstack([rng.normal(0, 1, (30, 4)), rng.normal(5, 1, (30, 4))])
    y = np.array(["Benigno"] * 30 + ["PortScan"] * 30)
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        model = train_random_forest(X, y, random_state=0)
        pred = model.predict(X)
    assert isinstance(model, RandomForestClassifier)
    assert model.class_weight == "balanced"
    assert model.n_jobs == -1
    assert model.n_estimators == 200
    assert set(model.classes_) == {"Benigno", "PortScan"}
    assert (pred == y).mean() > 0.95


# --- Redes ----------------------------------------------------------------------


@pytest.mark.parametrize(
    "model",
    [ResidualMLP(10, N_CLASSES, width=16, n_blocks=2), CNN1D(10, N_CLASSES)],
    ids=["residual_mlp", "cnn1d"],
)
def test_models_output_shape(model):
    model.eval()
    with torch.no_grad():
        out = model(torch.randn(7, 10))
    assert out.shape == (7, N_CLASSES)


def test_train_model_learns_separable_toy_data():
    X_tr, y_tr = _toy(seed=0)
    X_va, y_va = _toy(seed=0, n_per_class=20)  # mismos centros (misma semilla)
    torch.manual_seed(0)
    model = ResidualMLP(X_tr.shape[1], N_CLASSES, width=32, n_blocks=2)
    out = train_model(model, X_tr, y_tr, X_va, y_va, epochs=15, batch_size=64, seed=0)
    assert out["best_macro_f1"] > 0.9
    assert isinstance(out["best_epoch"], int)
    assert len(out["history"]) >= out["best_epoch"]
    assert set(out["history"][0]) == {"epoch", "train_loss", "val_macro_f1"}
    assert out["scaler_mean"].shape == (X_tr.shape[1],)
    assert out["scaler_std"].shape == (X_tr.shape[1],)
    assert (out["scaler_std"] >= 1e-2).all()


def test_artifact_roundtrip_gives_same_predictions(tmp_path):
    cols = feature_columns()
    model, out, X = _trained_small_mlp(len(cols))
    path = tmp_path / "m.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp")
    art = load_artifact(str(path))
    assert art.classes == CLASSES
    assert art.feature_columns == cols
    assert art.use_dst_port is False
    assert art.arch == "residual_mlp"
    p = art.predict_proba(X)
    assert p.dtype == np.float32
    assert p.shape == (len(X), N_CLASSES)
    np.testing.assert_allclose(p.sum(axis=1), 1.0, rtol=1e-5)
    # Un segundo artefacto cargado da lo mismo.
    np.testing.assert_allclose(load_artifact(str(path)).predict_proba(X), p, rtol=1e-6)


def test_preprocess_is_shared_by_training_and_predict(tmp_path):
    cols = feature_columns()
    model, out, X = _trained_small_mlp(len(cols))
    path = tmp_path / "m.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp")
    art = load_artifact(str(path))
    model.eval()
    with torch.no_grad():
        Z = preprocess(X, out["scaler_mean"], out["scaler_std"])
        manual = torch.softmax(model(torch.from_numpy(Z)), dim=1).numpy()
    np.testing.assert_allclose(art.predict_proba(X), manual, rtol=1e-5, atol=1e-6)


def test_constant_train_column_does_not_blow_up_live_value(tmp_path):
    # Una columna siempre 0 en train (desviación 0) y un valor 1 en vivo:
    # sin suelo/recorte daría un z de ~7e5. Debe quedar acotado en [-10, 10].
    from nids.models import fit_scaler

    cols = feature_columns()
    X, y = _toy(n_features=len(cols))
    X[:, 0] = 0.0
    mean, std = fit_scaler(X)
    assert std[0] >= 1e-2
    live = X[:5].copy()
    live[:, 0] = 1.0
    Z = preprocess(live, mean, std)
    assert np.abs(Z).max() <= 10.0
    huge = X[:5].copy() * 1e12
    assert np.abs(preprocess(huge, mean, std)).max() <= 10.0

    torch.manual_seed(0)
    model = ResidualMLP(len(cols), N_CLASSES, width=16, n_blocks=1)
    out = train_model(model, X, y, X, y, epochs=2, batch_size=64, seed=0)
    path = tmp_path / "c.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp")
    p = load_artifact(str(path)).predict_proba(live)
    assert np.isfinite(p).all()
    np.testing.assert_allclose(p.sum(axis=1), 1.0, rtol=1e-5)


def test_load_artifact_rejects_mismatched_feature_columns(tmp_path):
    cols = feature_columns()
    model, out, _ = _trained_small_mlp(len(cols))
    swapped = [cols[1], cols[0]] + cols[2:]  # mismo contenido, otro orden
    renamed = cols[:-1] + ["otra_columna"]
    for i, bad in enumerate([swapped, renamed]):
        path = tmp_path / f"bad{i}.pt"
        save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, bad, "residual_mlp")
        with pytest.raises(ValueError):
            load_artifact(str(path))


def test_load_artifact_rejects_unknown_arch(tmp_path):
    cols = feature_columns()
    model, out, _ = _trained_small_mlp(len(cols))
    path = tmp_path / "m.pt"
    save_artifact(
        str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "transformer",
        model_kwargs={"n_features": len(cols), "n_classes": N_CLASSES},
    )
    with pytest.raises(ValueError):
        load_artifact(str(path))


def test_artifact_with_dst_port_loads(tmp_path):
    cols = feature_columns(use_dst_port=True)
    X, y = _toy(n_features=len(cols))
    torch.manual_seed(0)
    model = CNN1D(len(cols), N_CLASSES)
    out = train_model(model, X, y, X, y, epochs=2, batch_size=64, seed=0)
    path = tmp_path / "d.pt"
    save_artifact(
        str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "cnn1d", use_dst_port=True
    )
    art = load_artifact(str(path))
    assert art.use_dst_port is True
    assert art.arch == "cnn1d"
    assert art.predict_proba(X).shape == (len(X), N_CLASSES)


# --- CLI ------------------------------------------------------------------------


def _synthetic_day(seed: int, n: int = 150) -> pd.DataFrame:
    rng = np.random.default_rng(seed)
    cols = feature_columns(use_dst_port=True)
    parts = []
    for k, label in enumerate(["Benigno", "PortScan", "DoS"]):
        feats = rng.normal(k * 5.0, 1.0, (n, len(cols)))
        df = pd.DataFrame(feats, columns=cols)
        df["bidirectional_first_seen_ms"] = np.sort(rng.integers(0, 3_600_000, size=n))
        df["label"] = label
        # Los parquet reales llevan las IPs; con calendario, el train las usa
        # para recalcular la herramienta de ataque.
        df["src_ip"] = "192.168.10.3"
        df["dst_ip"] = "192.168.10.50"
        parts.append(df)
    return pd.concat(parts, ignore_index=True)


def test_cli_trains_and_writes_artifacts(tmp_path):
    from nids.train import main

    processed = tmp_path / "processed"
    processed.mkdir()
    for i, day in enumerate(["monday", "tuesday"]):
        _synthetic_day(i).to_parquet(processed / f"{day}.parquet", index=False)
    out = tmp_path / "artifacts"
    rc = main([
        "--processed", str(processed), "--days", "monday", "tuesday", "--out", str(out),
        "--epochs", "2", "--max-rows-per-class", "80", "--seed", "0",
    ])
    assert rc == 0
    assert (out / "best.pt").exists()
    assert (out / "report_rf.json").exists()
    assert (out / "report_comparison.md").exists()
    rf = json.loads((out / "report_rf.json").read_text())
    assert "macro_f1" in rf
    assert rf["recall_by_attack"] == {}  # ningún flujo sintético cae en una ventana
    art = load_artifact(str(out / "best.pt"))
    assert art.use_dst_port is False
    text = (out / "report_comparison.md").read_text()
    assert "rf" in text and "residual_mlp" in text and "cnn1d" in text


def test_cli_missing_processed_files_fails(tmp_path, capsys):
    from nids.train import main

    rc = main(["--processed", str(tmp_path), "--days", "monday", "--out", str(tmp_path / "a")])
    assert rc != 0
    assert "monday" in capsys.readouterr().err


def test_cli_prints_per_class_counts(tmp_path, capsys):
    from nids.train import main

    processed = tmp_path / "processed"
    processed.mkdir()
    _synthetic_day(0).to_parquet(processed / "monday.parquet", index=False)
    rc = main([
        "--processed", str(processed), "--days", "monday", "--out", str(tmp_path / "a"),
        "--models", "rf", "--seed", "0",
    ])
    assert rc == 0
    out = capsys.readouterr().out
    assert "train" in out and "val" in out and "test" in out
    for label in CLASSES:
        assert label in out
