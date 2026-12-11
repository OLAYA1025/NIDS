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
    FTTransformer,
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
    assert set(out["history"][0]) == {
        "epoch", "train_loss", "val_macro_f1", "val_loss", "epoch_seconds",
    }
    for h in out["history"]:
        assert np.isfinite(h["val_loss"]) and h["val_loss"] >= 0
        assert np.isfinite(h["epoch_seconds"]) and h["epoch_seconds"] >= 0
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


# --- Tope de tamaño de paquete y artefacto v2 ---------------------------------


def test_cap_packet_sizes_caps_only_ps_columns():
    from nids.models import PS_CAP_BYTES, cap_packet_sizes

    assert PS_CAP_BYTES == 1514
    cols = feature_columns(use_dst_port=True)
    X = np.full((3, len(cols)), 50_000.0, dtype=np.float64)
    X[1] = 100.0
    orig = X.copy()
    out = cap_packet_sizes(X, cols)
    assert out.dtype == np.float32
    np.testing.assert_array_equal(X, orig)  # la entrada no se toca
    for j, c in enumerate(cols):
        if c.endswith(("_min_ps", "_mean_ps", "_max_ps")):
            assert out[0, j] == 1514.0, c
        elif c.endswith("_stddev_ps"):
            assert out[0, j] == 757.0, c
        else:
            assert out[0, j] == 50_000.0, c
    np.testing.assert_array_equal(out[1], 100.0)  # valores bajo el tope intactos
    n_ps = sum(c.endswith("_ps") for c in cols)
    assert n_ps == 12


def test_artifact_cap_ps_roundtrip_and_applied_in_predict(tmp_path):
    from nids.models import cap_packet_sizes

    cols = feature_columns()
    model, out, X = _trained_small_mlp(len(cols))
    path = tmp_path / "cap.pt"
    save_artifact(
        str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp", cap_ps=True
    )
    assert torch.load(str(path), weights_only=True)["format_version"] == 2
    art = load_artifact(str(path))
    assert art.cap_ps is True
    big = X.copy()
    j = cols.index("bidirectional_max_ps")
    big[:, j] = 1e9
    with torch.no_grad():
        Z = preprocess(cap_packet_sizes(big, cols), out["scaler_mean"], out["scaler_std"])
        manual = torch.softmax(model(torch.from_numpy(Z)), dim=1).numpy()
    np.testing.assert_allclose(art.predict_proba(big), manual, rtol=1e-5, atol=1e-6)
    # Sin tope por defecto.
    path2 = tmp_path / "nocap.pt"
    save_artifact(str(path2), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp")
    assert load_artifact(str(path2)).cap_ps is False


def test_load_v1_artifact_still_works(tmp_path):
    cols = feature_columns()
    model, out, X = _trained_small_mlp(len(cols))
    payload = {
        "format_version": 1,
        "arch": "residual_mlp",
        "model_kwargs": dict(model.init_kwargs),
        "state_dict": {k: v.detach().cpu() for k, v in model.state_dict().items()},
        "scaler_mean": torch.as_tensor(out["scaler_mean"]),
        "scaler_std": torch.as_tensor(out["scaler_std"]),
        "classes": list(CLASSES),
        "feature_columns": list(cols),
        "use_dst_port": False,
    }
    path = tmp_path / "v1.pt"
    torch.save(payload, str(path))
    art = load_artifact(str(path))
    assert art.cap_ps is False
    big = X.copy()
    big[:, cols.index("bidirectional_max_ps")] = 1e9
    with torch.no_grad():
        Z = preprocess(big, out["scaler_mean"], out["scaler_std"])  # sin tope
        manual = torch.softmax(model(torch.from_numpy(Z)), dim=1).numpy()
    np.testing.assert_allclose(art.predict_proba(big), manual, rtol=1e-5, atol=1e-6)
    # Versiones desconocidas se rechazan.
    payload["format_version"] = 3
    torch.save(payload, str(path))
    with pytest.raises(ValueError):
        load_artifact(str(path))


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


# --- Aumento de latencia ----------------------------------------------------------


def _lat_row(**values) -> np.ndarray:
    cols = feature_columns()
    row = np.zeros(len(cols), dtype=np.float32)
    for k, v in values.items():
        row[cols.index(k)] = v
    return row


def test_augment_latency_two_packet_flow_shifts_duration_and_piat():
    from nids.models import augment_latency

    cols = feature_columns()
    # Escaneo SYN / RST: 1 paquete en cada sentido, respuesta casi instantánea.
    row = _lat_row(
        bidirectional_packets=2, src2dst_packets=1, dst2src_packets=1,
        bidirectional_duration_ms=0.5, bidirectional_min_piat_ms=0.5,
        bidirectional_mean_piat_ms=0.5, bidirectional_max_piat_ms=0.5,
        bidirectional_stddev_piat_ms=0.0, bidirectional_bytes=118.0,
    )
    X = np.tile(row, (50, 1))
    out = augment_latency(X, cols, np.random.default_rng(0), max_rtt_ms=300.0, p=1.0)
    assert out.dtype == np.float32 and out is not X
    np.testing.assert_array_equal(X, np.tile(row, (50, 1)))  # entrada intacta
    c = {k: cols.index(k) for k in cols}
    r = out[:, c["bidirectional_duration_ms"]] - 0.5
    assert (r >= 0.1 - 1e-4).all() and (r <= 300.0 + 1e-3).all()
    assert len(np.unique(r)) > 1  # cada fila su propio retardo
    # Un solo hueco entre paquetes: min = mean = max = nueva duración.
    for k in ("bidirectional_min_piat_ms", "bidirectional_mean_piat_ms", "bidirectional_max_piat_ms"):
        np.testing.assert_allclose(out[:, c[k]], 0.5 + r, rtol=1e-5)
    assert (out[:, c["bidirectional_stddev_piat_ms"]] == 0).all()
    # src2dst solo tiene 1 paquete: su duración no cambia.
    assert (out[:, c["src2dst_duration_ms"]] == 0).all()
    untouched = [j for k, j in c.items() if k not in {
        "bidirectional_duration_ms", "bidirectional_min_piat_ms", "bidirectional_mean_piat_ms",
        "bidirectional_max_piat_ms", "bidirectional_stddev_piat_ms"}]
    np.testing.assert_array_equal(out[:, untouched], X[:, untouched])


def test_augment_latency_shifts_src2dst_duration_when_two_or_more_packets():
    from nids.models import augment_latency

    cols = feature_columns()
    row = _lat_row(bidirectional_packets=5, src2dst_packets=3, dst2src_packets=2,
                   bidirectional_duration_ms=10.0, src2dst_duration_ms=8.0,
                   bidirectional_min_piat_ms=1.0, bidirectional_max_piat_ms=4.0,
                   bidirectional_stddev_piat_ms=1.5)
    out = augment_latency(row[None, :], cols, np.random.default_rng(1), p=1.0)[0]
    r = out[cols.index("bidirectional_duration_ms")] - 10.0
    assert out[cols.index("src2dst_duration_ms")] == pytest.approx(8.0 + r, rel=1e-5)
    assert out[cols.index("bidirectional_mean_piat_ms")] == pytest.approx((10.0 + r) / 4, rel=1e-5)
    # Con más de 2 paquetes min y stddev no cambian.
    assert out[cols.index("bidirectional_min_piat_ms")] == 1.0
    assert out[cols.index("bidirectional_stddev_piat_ms")] == 1.5


def test_augment_latency_leaves_unanswered_and_unselected_rows():
    from nids.models import augment_latency

    cols = feature_columns()
    answered = _lat_row(bidirectional_packets=2, src2dst_packets=1, dst2src_packets=1,
                        bidirectional_duration_ms=0.5)
    unanswered = _lat_row(bidirectional_packets=3, src2dst_packets=3, dst2src_packets=0,
                          bidirectional_duration_ms=2000.0, src2dst_duration_ms=2000.0)
    X = np.vstack([unanswered] * 20)
    out = augment_latency(X, cols, np.random.default_rng(0), p=1.0)
    np.testing.assert_array_equal(out, X)
    # p=0: nada elegido.
    X2 = np.vstack([answered] * 20)
    np.testing.assert_array_equal(augment_latency(X2, cols, np.random.default_rng(0), p=0.0), X2)
    # p=0.5: unas filas cambian y otras quedan idénticas.
    X3 = np.vstack([answered] * 200)
    out3 = augment_latency(X3, cols, np.random.default_rng(0), p=0.5)
    changed = (out3 != X3).any(axis=1)
    assert 50 < changed.sum() < 150
    np.testing.assert_array_equal(out3[~changed], X3[~changed])


def test_augment_latency_never_negative_or_nan():
    from nids.models import augment_latency

    cols = feature_columns()
    rng = np.random.default_rng(0)
    X = np.abs(rng.normal(0, 50, (500, len(cols)))).astype(np.float32)
    for k in ("bidirectional_packets", "src2dst_packets", "dst2src_packets"):
        X[:, cols.index(k)] = rng.integers(0, 4, 500)
    X[:5] = 0.0  # flujos vacíos (0 paquetes)
    X[5:10, cols.index("src2dst_packets")] = 1
    X[5:10, cols.index("dst2src_packets")] = 0
    X[5:10, cols.index("bidirectional_packets")] = 1  # un solo paquete, sin respuesta
    out = augment_latency(X, cols, np.random.default_rng(1), p=1.0)
    assert np.isfinite(out).all()
    assert (out >= 0).all()
    np.testing.assert_array_equal(out[:10], X[:10])


def test_augment_latency_keeps_piat_stats_consistent():
    from nids.models import augment_latency

    cols = feature_columns()
    c = {k: cols.index(k) for k in cols}
    rng = np.random.default_rng(0)
    n = 1000
    X = np.zeros((n, len(cols)), dtype=np.float32)
    for i in range(n):
        s2d = int(rng.integers(1, 10))
        d2s = int(rng.integers(1, 10))
        gaps = rng.exponential(rng.uniform(0.01, 200.0), s2d + d2s - 1)
        X[i, c["src2dst_packets"]] = s2d
        X[i, c["dst2src_packets"]] = d2s
        X[i, c["bidirectional_packets"]] = s2d + d2s
        X[i, c["bidirectional_duration_ms"]] = gaps.sum()
        X[i, c["bidirectional_min_piat_ms"]] = gaps.min()
        X[i, c["bidirectional_mean_piat_ms"]] = gaps.mean()
        X[i, c["bidirectional_max_piat_ms"]] = gaps.max()
        X[i, c["bidirectional_stddev_piat_ms"]] = gaps.std()
    out = augment_latency(X, cols, np.random.default_rng(1), p=1.0)
    lo = out[:, c["bidirectional_min_piat_ms"]]
    mean = out[:, c["bidirectional_mean_piat_ms"]]
    hi = out[:, c["bidirectional_max_piat_ms"]]
    tol = 1e-4 * np.maximum(mean, 1.0)
    assert (lo <= mean + tol).all()
    assert (mean <= hi + tol).all()
    two = out[:, c["bidirectional_packets"]] == 2
    assert two.any()
    assert (out[two, c["bidirectional_stddev_piat_ms"]] == 0).all()


def test_augment_latency_missing_column_raises():
    from nids.models import augment_latency

    cols = [c for c in feature_columns() if c != "bidirectional_max_piat_ms"]
    with pytest.raises(ValueError, match="bidirectional_max_piat_ms"):
        augment_latency(np.zeros((3, len(cols)), dtype=np.float32), cols, np.random.default_rng(0))


def test_train_model_with_augment_is_reproducible():
    X, y = _toy(n_features=8)
    seen: list[np.ndarray] = []

    def aug(Xr, rng):
        seen.append(rng.random(3))
        return Xr + rng.normal(0, 0.1, Xr.shape).astype(np.float32)

    def run():
        torch.manual_seed(0)
        model = ResidualMLP(8, N_CLASSES, width=16, n_blocks=1)
        out = train_model(model, X, y, X, y, epochs=3, batch_size=64, patience=10, seed=7, augment=aug)
        return model, out

    m1, o1 = run()
    first = list(seen)
    seen.clear()
    m2, o2 = run()
    assert len(first) == 3  # una vez por época
    # Generador sembrado con seed + época: distinto cada época, igual entre ejecuciones.
    for e, draw in enumerate(first, start=1):
        np.testing.assert_array_equal(draw, np.random.default_rng(7 + e).random(3))
        np.testing.assert_array_equal(draw, seen[e - 1])
    for k in m1.state_dict():
        assert torch.equal(m1.state_dict()[k], m2.state_dict()[k])
    # El escalador se calcula con el train SIN aumentar.
    from nids.models import fit_scaler

    mean, std = fit_scaler(X)
    np.testing.assert_array_equal(o1["scaler_mean"], mean)
    np.testing.assert_array_equal(o1["scaler_std"], std)
    # Sin aumento sigue dando lo mismo que antes y difiere del aumentado.
    torch.manual_seed(0)
    m3 = ResidualMLP(8, N_CLASSES, width=16, n_blocks=1)
    train_model(m3, X, y, X, y, epochs=3, batch_size=64, patience=10, seed=7)
    assert any(not torch.equal(m1.state_dict()[k], m3.state_dict()[k]) for k in m1.state_dict())


# --- Dispositivo, optimizador y ablaciones (T2) ----------------------------------


def _n_params(model) -> int:
    return sum(p.numel() for p in model.parameters())


def test_train_model_explicit_cpu_matches_default():
    X, y = _toy(n_features=8)
    states = []
    for kwargs in ({}, {"device": "cpu"}):
        torch.manual_seed(0)
        model = ResidualMLP(8, N_CLASSES, width=16, n_blocks=2)
        train_model(model, X, y, X, y, epochs=3, batch_size=64, seed=0, **kwargs)
        states.append(model.state_dict())
    for k in states[0]:
        assert torch.equal(states[0][k], states[1][k])


@pytest.mark.skipif(not torch.cuda.is_available(), reason="sin GPU")
def test_train_model_on_cuda_returns_cpu_model():
    X, y = _toy(n_features=8)
    torch.manual_seed(0)
    model = ResidualMLP(8, N_CLASSES, width=16, n_blocks=1)
    out = train_model(model, X, y, X, y, epochs=2, batch_size=64, seed=0, device="cuda")
    assert all(p.device.type == "cpu" for p in model.parameters())
    assert np.isfinite(out["history"][0]["val_loss"])


def test_batchnorm_ablation_removes_two_params_per_feature_per_block():
    with_bn = ResidualMLP(10, N_CLASSES, width=16, n_blocks=3)
    without = ResidualMLP(10, N_CLASSES, width=16, n_blocks=3, batchnorm=False)
    assert _n_params(with_bn) - _n_params(without) == 2 * 16 * 3
    assert not any(isinstance(m, torch.nn.BatchNorm1d) for m in without.modules())


def test_residual_ablation_changes_output_with_same_weights():
    torch.manual_seed(0)
    a = ResidualMLP(10, N_CLASSES, width=16, n_blocks=2)
    b = ResidualMLP(10, N_CLASSES, width=16, n_blocks=2, residual=False)
    b.load_state_dict(a.state_dict())  # mismas claves: solo cambia el atajo
    a.eval()
    b.eval()
    x = torch.randn(5, 10)
    with torch.no_grad():
        assert not torch.allclose(a(x), b(x))


def test_ablation_flags_roundtrip_in_artifact(tmp_path):
    cols = feature_columns()
    X, y = _toy(n_features=len(cols))
    torch.manual_seed(0)
    model = ResidualMLP(len(cols), N_CLASSES, width=16, n_blocks=1, residual=False, batchnorm=False)
    out = train_model(model, X, y, X, y, epochs=2, batch_size=64, seed=0)
    path = tmp_path / "abl.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp")
    art = load_artifact(str(path))
    assert art.model.init_kwargs["residual"] is False
    assert art.model.init_kwargs["batchnorm"] is False
    expected = torch.softmax(model(torch.from_numpy(preprocess(X, out["scaler_mean"], out["scaler_std"]))), 1)
    np.testing.assert_allclose(art.predict_proba(X), expected.detach().numpy(), rtol=1e-4, atol=1e-5)


def test_old_payload_without_ablation_keys_loads(tmp_path):
    cols = feature_columns()
    model, out, X = _trained_small_mlp(len(cols))
    kwargs = dict(model.init_kwargs)
    kwargs.pop("residual")
    kwargs.pop("batchnorm")
    payload = {
        "format_version": 2,
        "arch": "residual_mlp",
        "model_kwargs": kwargs,
        "state_dict": {k: v.detach().cpu() for k, v in model.state_dict().items()},
        "scaler_mean": torch.as_tensor(out["scaler_mean"]),
        "scaler_std": torch.as_tensor(out["scaler_std"]),
        "classes": list(CLASSES),
        "feature_columns": list(cols),
        "use_dst_port": False,
        "cap_ps": False,
    }
    path = tmp_path / "old.pt"
    torch.save(payload, str(path))
    art = load_artifact(str(path))
    assert art.model.init_kwargs["residual"] is True and art.model.init_kwargs["batchnorm"] is True
    assert art.predict_proba(X).shape == (len(X), N_CLASSES)


def test_default_residual_mlp_artifact_omits_ablation_keys(tmp_path):
    # Compatible con main: un modelo normal se guarda con el formato de siempre.
    cols = feature_columns()
    model, out, X = _trained_small_mlp(len(cols))
    path = tmp_path / "default.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp")
    kwargs = torch.load(str(path), weights_only=True)["model_kwargs"]
    assert "residual" not in kwargs and "batchnorm" not in kwargs
    art = load_artifact(str(path))
    assert art.model.init_kwargs["residual"] is True and art.model.init_kwargs["batchnorm"] is True
    np.testing.assert_allclose(art.predict_proba(X), _proba(model, out, X), rtol=1e-4, atol=1e-5)


def test_ablation_artifact_keeps_only_non_default_keys(tmp_path):
    cols = feature_columns()
    X, y = _toy(n_features=len(cols))
    torch.manual_seed(0)
    model = ResidualMLP(len(cols), N_CLASSES, width=16, n_blocks=1, residual=False)
    out = train_model(model, X, y, X, y, epochs=2, batch_size=64, seed=0)
    path = tmp_path / "abl_res.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "residual_mlp")
    kwargs = torch.load(str(path), weights_only=True)["model_kwargs"]
    assert kwargs["residual"] is False
    assert "batchnorm" not in kwargs
    art = load_artifact(str(path))
    assert art.model.init_kwargs["residual"] is False and art.model.init_kwargs["batchnorm"] is True
    np.testing.assert_allclose(art.predict_proba(X), _proba(model, out, X), rtol=1e-4, atol=1e-5)


def test_artifact_with_explicit_true_ablation_keys_loads(tmp_path):
    # Formato de la noche del 2026-12-10: las claves están, con True.
    cols = feature_columns()
    model, out, X = _trained_small_mlp(len(cols))
    assert model.init_kwargs["residual"] is True
    payload = {
        "format_version": 2,
        "arch": "residual_mlp",
        "model_kwargs": dict(model.init_kwargs),
        "state_dict": {k: v.detach().cpu() for k, v in model.state_dict().items()},
        "scaler_mean": torch.as_tensor(out["scaler_mean"]),
        "scaler_std": torch.as_tensor(out["scaler_std"]),
        "classes": list(CLASSES),
        "feature_columns": list(cols),
        "use_dst_port": False,
        "cap_ps": False,
    }
    path = tmp_path / "explicit.pt"
    torch.save(payload, str(path))
    art = load_artifact(str(path))
    np.testing.assert_allclose(art.predict_proba(X), _proba(model, out, X), rtol=1e-4, atol=1e-5)


def _proba(model, out, X):
    with torch.no_grad():
        model.eval()
        Z = torch.from_numpy(preprocess(X, out["scaler_mean"], out["scaler_std"]))
        return torch.softmax(model(Z), 1).numpy()


def test_class_weighted_false_uses_unweighted_cross_entropy(monkeypatch):
    import torch.nn.functional as F

    X, y = _toy(n_per_class=60, n_features=8)
    keep = np.concatenate([np.flatnonzero(y == 0)[:60]] + [np.flatnonzero(y == k)[:8] for k in range(1, N_CLASSES)])
    X, y = X[keep], y[keep]  # clases desbalanceadas: los pesos "balanced" no son 1
    seen = []
    real = torch.nn.CrossEntropyLoss

    def spy(*a, **k):
        seen.append(k.get("weight"))
        return real(*a, **k)

    monkeypatch.setattr(torch.nn, "CrossEntropyLoss", spy)
    vals = {}
    for weighted in (True, False):
        torch.manual_seed(0)
        model = ResidualMLP(8, N_CLASSES, width=16, n_blocks=1)
        # lr=0: los pesos no cambian, así que val_loss es calculable a mano.
        out = train_model(model, X, y, X, y, epochs=1, lr=0.0, batch_size=32, seed=0, class_weighted=weighted)
        vals[weighted] = out["history"][0]["val_loss"]
        Z = preprocess(X, out["scaler_mean"], out["scaler_std"])
        model.eval()
        with torch.no_grad():
            logits = model(torch.from_numpy(Z))
        if not weighted:
            np.testing.assert_allclose(vals[False], F.cross_entropy(logits, torch.from_numpy(y)).item(), rtol=1e-5)
    assert seen[0] is not None and seen[1] is None
    assert vals[True] != pytest.approx(vals[False])


# --- FT-Transformer -------------------------------------------------------------


def _small_ft(n_features: int = 8, **kw):
    kw = {"d_token": 16, "n_blocks": 2, "n_heads": 2, **kw}
    return FTTransformer(n_features, N_CLASSES, **kw)


def test_ft_transformer_output_shape_and_param_count():
    m = _small_ft(10)
    m.eval()
    with torch.no_grad():
        assert m(torch.randn(7, 10)).shape == (7, N_CLASSES)
    assert m.n_classes == N_CLASSES
    assert m.init_kwargs["d_token"] == 16 and m.init_kwargs["n_blocks"] == 2
    # Tamaño por defecto con las 59 features reales: ~63.000 parámetros (R3).
    full = FTTransformer(len(feature_columns()), N_CLASSES)
    n = sum(p.numel() for p in full.parameters())
    assert 0.85 * 63_000 <= n <= 1.15 * 63_000, n


def test_ft_transformer_attention_maps():
    m = _small_ft(8)
    maps = m.attention_maps(torch.randn(20, 8))
    assert maps.shape == (2, 8)
    assert (maps >= 0).all() and (maps <= 1).all()
    assert (maps.sum(dim=1) <= 1 + 1e-5).all()
    assert maps.requires_grad is False


def test_ft_transformer_artifact_roundtrip(tmp_path):
    cols = feature_columns()
    X, y = _toy(n_features=len(cols))
    torch.manual_seed(0)
    model = FTTransformer(len(cols), N_CLASSES, d_token=16, n_blocks=1, n_heads=2)
    out = train_model(model, X, y, X, y, epochs=1, batch_size=64, seed=0, lr=1e-4)
    path = tmp_path / "ft.pt"
    save_artifact(str(path), model, out["scaler_mean"], out["scaler_std"], CLASSES, cols, "ft_transformer")
    art = load_artifact(str(path))
    assert art.arch == "ft_transformer"
    p = art.predict_proba(X)
    assert p.shape == (len(X), N_CLASSES)
    np.testing.assert_allclose(p.sum(axis=1), 1.0, rtol=1e-5)
    mean, std = out["scaler_mean"], out["scaler_std"]
    with torch.no_grad():
        direct = torch.softmax(model.eval()(torch.from_numpy(preprocess(X, mean, std))), dim=1).numpy()
    np.testing.assert_allclose(p, direct, rtol=1e-5, atol=1e-6)


def test_ft_transformer_learns_separable_toy_data():
    X_tr, y_tr = _toy(seed=0)
    X_va, y_va = _toy(seed=0, n_per_class=20)
    torch.manual_seed(0)
    model = _small_ft(X_tr.shape[1])
    out = train_model(model, X_tr, y_tr, X_va, y_va, epochs=3, batch_size=32, seed=0, lr=1e-3)
    assert out["best_macro_f1"] > 0.9


def test_cli_ft_transformer_only_when_requested(tmp_path):
    from nids.train import ARCH_DEFAULTS, DEFAULT_MODELS, main

    assert DEFAULT_MODELS == ["rf", "residual_mlp", "cnn1d"]
    assert ARCH_DEFAULTS["ft_transformer"] == {"lr": 1e-4, "weight_decay": 1e-5}
    processed = tmp_path / "processed"
    processed.mkdir()
    for i, day in enumerate(["monday", "tuesday"]):
        _synthetic_day(i).to_parquet(processed / f"{day}.parquet", index=False)
    common = [
        "--processed", str(processed), "--days", "monday", "tuesday",
        "--epochs", "1", "--max-rows-per-class", "40", "--seed", "0", "--device", "cpu",
    ]
    out1 = tmp_path / "a1"
    assert main([*common, "--out", str(out1)]) == 0
    assert not (out1 / "report_ft_transformer.json").exists()
    out2 = tmp_path / "a2"
    assert main([*common, "--out", str(out2), "--models", "ft_transformer"]) == 0
    assert (out2 / "report_ft_transformer.json").exists()


def test_predict_batch_small_for_ft_transformer_default_for_others():
    from nids.models import PREDICT_BATCH, _predict_logits

    assert PREDICT_BATCH == 65536
    assert FTTransformer.predict_batch == 2048
    assert not hasattr(ResidualMLP, "predict_batch")
    sizes = {}
    for name, model in {"ft": _small_ft(6), "mlp": ResidualMLP(6, N_CLASSES, width=8, n_blocks=1)}.items():
        sizes[name] = []
        model.register_forward_hook(lambda m, i, o, k=name: sizes[k].append(len(i[0])))
        _predict_logits(model, np.zeros((5000, 6), dtype=np.float32))
    assert sizes["ft"] == [2048, 2048, 904]
    assert sizes["mlp"] == [5000]
