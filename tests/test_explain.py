import numpy as np
import pandas as pd
import pytest
import torch

from nids.config import CLASSES, feature_columns
from nids.explain import (
    attributions_by_class,
    integrated_gradients,
    model_inputs,
    pretty_feature,
)
from nids.models import CNN1D, Artifact, FTTransformer, ResidualMLP, train_model

N = len(CLASSES)


def _logits(model, Z):
    model.eval()
    with torch.no_grad():
        return model(torch.as_tensor(Z, dtype=torch.float32)).numpy()


@pytest.mark.parametrize(
    "make",
    [
        lambda: ResidualMLP(6, N, width=16, n_blocks=2),
        lambda: CNN1D(6, N),
        lambda: FTTransformer(6, N, d_token=8, n_blocks=1, n_heads=2),
    ],
)
def test_completeness(make):
    torch.manual_seed(0)
    model = make()
    model.eval()
    rng = np.random.default_rng(0)
    Z = rng.normal(size=(5, 6)).astype(np.float32)
    target = np.array([0, 1, 2, 3, 4])
    attr = integrated_gradients(model, Z, target, steps=128)
    assert attr.shape == (5, 6)
    lz = _logits(model, Z)[np.arange(5), target]
    lb = _logits(model, np.zeros_like(Z))[np.arange(5), target]
    np.testing.assert_allclose(attr.sum(axis=1), lz - lb, rtol=1e-2, atol=1e-4)


def test_integrated_gradients_leaves_model_untouched():
    torch.manual_seed(0)
    model = ResidualMLP(6, N, width=16, n_blocks=1)
    model.eval()
    Z = np.random.default_rng(0).normal(size=(4, 6)).astype(np.float32)
    integrated_gradients(model, Z, 0, steps=8)
    assert not model.training
    assert all(p.grad is None for p in model.parameters())
    assert all(p.requires_grad for p in model.parameters())


def test_batching_does_not_change_result_and_accepts_baseline():
    torch.manual_seed(0)
    model = ResidualMLP(6, N, width=16, n_blocks=1)
    Z = np.random.default_rng(1).normal(size=(7, 6)).astype(np.float32)
    base = np.full(6, 0.5, dtype=np.float32)
    a = integrated_gradients(model, Z, 2, baseline=base, steps=16, batch_size=4096)
    b = integrated_gradients(model, Z, 2, baseline=base, steps=16, batch_size=20)  # 1 fila por pasada
    c = integrated_gradients(model, Z, 2, baseline=base, steps=16, batch_size=5)  # pasos partidos
    np.testing.assert_allclose(a, b, atol=1e-5)
    np.testing.assert_allclose(a, c, atol=1e-5)
    d = integrated_gradients(model, Z, 2, baseline=base, steps=256)
    lz = _logits(model, Z)[:, 2]
    lb = _logits(model, np.tile(base, (7, 1)))[:, 2]
    np.testing.assert_allclose(d.sum(axis=1), lz - lb, rtol=1e-2, atol=1e-3)


def test_feature_zero_dominates_when_it_decides_the_class():
    rng = np.random.default_rng(0)
    n_features = 5
    X = rng.normal(size=(600, n_features)).astype(np.float32)
    y = (X[:, 0] > 0).astype(np.int64)
    torch.manual_seed(0)
    model = ResidualMLP(n_features, N, width=16, n_blocks=1)
    fit = train_model(model, X, y, X, y, epochs=15, batch_size=64, seed=0)
    cols = [f"f{i}" for i in range(n_features)]
    art = Artifact(model, fit["scaler_mean"], fit["scaler_std"], list(CLASSES), cols, False, "residual_mlp")
    df = attributions_by_class(art, X, y, per_class=200, seed=0, target="true")
    assert set(df.columns) == {"clase", "feature", "media_abs", "media", "n"}
    for clase in ("Benigno", "PortScan"):
        sub = df[df["clase"] == clase].sort_values("media_abs", ascending=False)
        assert sub.iloc[0]["feature"] == "f0"
        assert (sub["n"] == 200).all()


def test_attributions_by_class_pred_and_sampling():
    X = np.random.default_rng(0).normal(size=(90, 4)).astype(np.float32)
    y = np.repeat([0, 1, 2], 30)
    torch.manual_seed(0)
    model = ResidualMLP(4, N, width=8, n_blocks=1)
    cols = [f"f{i}" for i in range(4)]
    art = Artifact(model, np.zeros(4, np.float32), np.ones(4, np.float32), list(CLASSES), cols, False, "residual_mlp")
    a = attributions_by_class(art, X, y, per_class=10, seed=3, target="pred")
    b = attributions_by_class(art, X, y, per_class=10, seed=3, target="pred")
    pd.testing.assert_frame_equal(a, b)
    assert set(a["clase"]) == {"Benigno", "PortScan", "DoS"}
    assert (a["n"] == 10).all()
    with pytest.raises(ValueError):
        attributions_by_class(art, X, y, target="otra")


@pytest.mark.parametrize("cap_ps", [False, True])
def test_model_inputs_matches_predict_proba(cap_ps):
    cols = feature_columns(use_dst_port=False)
    rng = np.random.default_rng(0)
    X = np.abs(rng.normal(3000, 2000, size=(10, len(cols)))).astype(np.float32)
    torch.manual_seed(0)
    model = ResidualMLP(len(cols), N, width=8, n_blocks=1)
    mean = rng.normal(size=len(cols)).astype(np.float32)
    std = (np.abs(rng.normal(size=len(cols))) + 0.5).astype(np.float32)
    art = Artifact(model, mean, std, list(CLASSES), cols, False, "residual_mlp", cap_ps=cap_ps)
    Z = model_inputs(art, X)
    logits = _logits(model, Z)
    expected = torch.softmax(torch.from_numpy(logits), dim=1).numpy()
    np.testing.assert_allclose(art.predict_proba(X), expected, atol=1e-6)
    if cap_ps:
        assert not np.allclose(Z, model_inputs(Artifact(model, mean, std, list(CLASSES), cols, False, "residual_mlp"), X))


def test_pretty_feature_is_readable():
    assert pretty_feature("bidirectional_duration_ms") == "Duración (ambos sentidos, ms)"
    assert pretty_feature("bidirectional_packets") == "Paquetes (ambos sentidos)"
    assert pretty_feature("src2dst_packets") == "Paquetes origen→destino"
    assert pretty_feature("bidirectional_syn_packets") == "Paquetes SYN (ambos sentidos)"
    assert pretty_feature("dst2src_stddev_ps") == "Desviación del tamaño de paquete destino→origen (B)"
    assert pretty_feature("algo_raro") == "algo_raro"
    names = [pretty_feature(c) for c in feature_columns(True)]
    assert len(set(names)) == len(names)
    assert not any("bidireccional" in n or n.startswith("bidirectional") for n in names)


def test_plots_write_nonempty_files(tmp_path):
    from nids.explain import plot_compare, plot_top_features

    rng = np.random.default_rng(0)
    feats = feature_columns(False)[:15]
    rows = []
    for c in CLASSES[:3]:
        for f in feats:
            rows.append({"clase": c, "feature": f, "media_abs": rng.random(), "media": rng.normal(), "n": 10})
    df = pd.DataFrame(rows)
    p1, p2 = tmp_path / "a.png", tmp_path / "b.png"
    plot_top_features(df, k=5, path=str(p1))
    plot_compare(df, df, "modelo A", "modelo B", "PortScan", k=5, path=str(p2))
    assert p1.stat().st_size > 0 and p2.stat().st_size > 0


def _day(seed: int, n: int = 150) -> pd.DataFrame:
    rng = np.random.default_rng(seed)
    cols = feature_columns(use_dst_port=True)
    parts = []
    for k, label in enumerate(["Benigno", "PortScan", "DoS"]):
        df = pd.DataFrame(rng.normal(k * 5.0, 1.0, (n, len(cols))), columns=cols)
        df["bidirectional_first_seen_ms"] = np.sort(rng.integers(0, 3_600_000, size=n))
        df["label"] = label
        df["src_ip"] = "192.168.10.3"
        df["dst_ip"] = "192.168.10.50"
        parts.append(df)
    return pd.concat(parts, ignore_index=True)


def test_cli_writes_all_files(tmp_path):
    from nids.explain import main
    from nids.train import main as train_main

    processed = tmp_path / "processed"
    processed.mkdir()
    _day(0).to_parquet(processed / "monday.parquet", index=False)
    arts = tmp_path / "artifacts"
    common = ["--processed", str(processed), "--days", "monday"]
    assert train_main([*common, "--out", str(arts), "--epochs", "1", "--models", "residual_mlp"]) == 0
    assert train_main([*common, "--out", str(arts), "--epochs", "1", "--models", "residual_mlp", "--cap-packet-size"]) == 0
    a, b = arts / "best.pt", arts / "best_cap.pt"
    out = tmp_path / "out"
    rc = main([
        "--model", str(a), "--compare", str(b), *common,
        "--split", "val", "--per-class", "20", "--seed", "0", "--out", str(out),
    ])
    assert rc == 0
    names = {p.name for p in out.iterdir()}
    assert {"atribuciones_best.csv", "atribuciones_best_cap.csv", "top_features_best.png",
            "top_features_best_cap.png", "explicacion.md"} <= names
    assert {f"compara_{c}.png" for c in ("Benigno", "PortScan", "DoS")} <= names
    for p in out.iterdir():
        assert p.stat().st_size > 0
    csv = pd.read_csv(out / "atribuciones_best.csv")
    assert list(csv.columns) == ["clase", "feature", "media_abs", "media", "n"]
    text = (out / "explicacion.md").read_text(encoding="utf-8")
    assert "gradientes integrados" in text.lower() and "completitud" in text.lower()


def test_cli_missing_model_fails_clearly(tmp_path, capsys):
    from nids.explain import main

    rc = main(["--model", str(tmp_path / "no.pt"), "--out", str(tmp_path / "o")])
    assert rc == 1
    assert "no.pt" in capsys.readouterr().err


def test_integrated_gradients_works_inside_no_grad():
    torch.manual_seed(0)
    model = ResidualMLP(6, N, width=8, n_blocks=1)
    Z = np.random.default_rng(0).normal(size=(3, 6)).astype(np.float32)
    expected = integrated_gradients(model, Z, 1, steps=8)
    with torch.no_grad():
        got = integrated_gradients(model, Z, 1, steps=8)
    np.testing.assert_allclose(got, expected, atol=1e-6)


def test_plot_titles_contain_both_model_names_and_are_not_clipped(tmp_path):
    from nids.explain import plot_compare, plot_top_features

    rng = np.random.default_rng(0)
    rows = [{"clase": c, "feature": f, "media_abs": rng.random(), "media": 0.0, "n": 5}
            for c in CLASSES for f in feature_columns(True)]
    df = pd.DataFrame(rows)
    fig = plot_compare(df, df, "best_cap", "best_cap_lat", "PortScan", k=12, path=str(tmp_path / "c.png"))
    title = fig._suptitle.get_text()
    assert "best_cap" in title and "best_cap_lat" in title and "PortScan" in title
    fig2 = plot_top_features(df, k=12, path=str(tmp_path / "t.png"), title="Peso de best_cap_lat")
    assert "best_cap_lat" in fig2._suptitle.get_text()
    # bbox_inches="tight": el PNG es más ancho que la figura si el título lo necesita, nunca recortado.
    from PIL import Image

    assert Image.open(tmp_path / "c.png").size[0] >= 100


def test_plots_do_not_change_global_matplotlib_style(tmp_path):
    import matplotlib

    from nids.explain import plot_top_features

    before = dict(matplotlib.rcParams)
    df = pd.DataFrame([{"clase": "Benigno", "feature": "protocol", "media_abs": 1.0, "media": 0.0, "n": 1}])
    plot_top_features(df, k=1, path=str(tmp_path / "t.png"))
    assert dict(matplotlib.rcParams) == before


def test_completeness_error_in_attrs_and_explanation_uses_real_steps(tmp_path):
    from nids.explain import write_explanation

    X = np.random.default_rng(0).normal(size=(60, 4)).astype(np.float32)
    y = np.repeat([0, 1, 2], 20)
    torch.manual_seed(0)
    model = ResidualMLP(4, N, width=8, n_blocks=1)
    cols = [f"f{i}" for i in range(4)]
    art = Artifact(model, np.zeros(4, np.float32), np.ones(4, np.float32), list(CLASSES), cols, False, "residual_mlp")
    df = attributions_by_class(art, X, y, per_class=20, steps=128)
    c = df.attrs["completitud"]
    assert c["n"] > 0 and 0 <= c["media"] <= c["max"] < 0.1
    write_explanation(tmp_path / "e.md", {"m": df}, "info", steps=128)
    text = (tmp_path / "e.md").read_text(encoding="utf-8")
    assert "128 pasos" in text and "64 pasos" not in text and "{steps}" not in text
    assert "error relativo medio" in text and "escala" in text and "logarít" in text.lower()
