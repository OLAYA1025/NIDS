"""Tests de nids.results con informes sintéticos (sin datos reales)."""

import json
from pathlib import Path

import numpy as np
import pandas as pd
import pytest

from nids import results
from nids.config import CLASSES


def _block(f1: float, recall: float) -> dict:
    return {
        "macro_f1": f1,
        "accuracy": 0.9,
        "per_class": {c: {"precision": 0.9, "recall": recall, "f1": f1, "support": 10} for c in CLASSES},
    }


def make_report(
    folder: Path,
    model: str,
    seed: int | None,
    val_ssp: float | None,
    test_ssp: float | None,
    cap: bool = True,
    lat: bool = True,
    ablation: str | None = "ninguna",
    epochs: int = 5,
    recall: float = 0.8,
    name: str | None = None,
    val_loss: bool = True,
) -> Path:
    """Escribe un report_*.json con los campos que escribe nids.train."""
    folder.mkdir(parents=True, exist_ok=True)
    rep: dict = {
        "model": model,
        "use_dst_port": False,
        "cap_packet_size": cap,
        "augment_latency": lat,
        "val": _block((val_ssp or 0.9) + 0.1, 0.99),
        "val_macro_f1": (val_ssp or 0.9) + 0.1,
        "macro_f1": (test_ssp or 0.9) + 0.1,
        "per_class": _block(0.9, 0.99)["per_class"],
        "train_seconds": 10.0 + (seed or 0),
        "n_params": None if model == "rf" else 1000,
    }
    if seed is not None:
        rep["seed"] = seed
    if ablation is not None:
        rep["ablation"] = ablation
    if val_ssp is not None:
        rep["val_sin_superpaquetes"] = _block(val_ssp, recall)
    if test_ssp is not None:
        rep["test_sin_superpaquetes"] = _block(test_ssp, recall)
    if model != "rf":
        rep["best_epoch"] = 3
        rep["history"] = [
            {"epoch": e + 1, "train_loss": 1.0 / (e + 1) + 0.01 * (seed or 0),
             "val_loss": 1.2 / (e + 1), "val_macro_f1": 0.5 + 0.05 * e}
            for e in range(epochs)
        ]
        if not val_loss:
            for rec in rep["history"]:
                del rec["val_loss"]
    path = folder / (name or f"report_{model}_x.json")
    path.write_text(json.dumps(rep))
    return path


@pytest.fixture
def runs(tmp_path: Path) -> Path:
    """3 semillas x 2 modelos x 2 variantes + 1 ablación (solo residual_mlp, cap_lat)."""
    for seed in range(3):
        for model, base in (("rf", 0.80), ("residual_mlp", 0.70)):
            for variant, cap, lat, delta in (("cap", True, False, 0.0), ("cap_lat", True, True, 0.05)):
                make_report(
                    tmp_path / "E1" / variant / f"s{seed}", model, seed,
                    val_ssp=base + delta + 0.01 * seed, test_ssp=base + delta - 0.02 + 0.01 * seed,
                    cap=cap, lat=lat, epochs=4 + seed,
                    name=f"report_{model}_{variant}.json",
                )
        make_report(
            tmp_path / "E2" / "sin_residual" / f"s{seed}", "residual_mlp", seed,
            val_ssp=0.60 + 0.01 * seed, test_ssp=0.58 + 0.01 * seed, ablation="sin_residual",
            name="report_residual_mlp_cap_lat_abl-sin_residual.json",
        )
    (tmp_path / "E1" / "report_comparison_cap.json").write_text("{}")
    return tmp_path


def test_load_reports_one_row_per_report(runs: Path) -> None:
    df = results.load_reports(runs)
    # 3 x 2 x 2 + 3 ablaciones; los report_comparison* no cuentan.
    assert len(df) == 15
    assert set(df["variant"]) == {"cap", "cap_lat"}
    assert set(df["ablation"]) == {"ninguna", "sin_residual"}
    assert {"val_ssp_macro_f1", "test_ssp_macro_f1", "path", "seed", "history"} <= set(df.columns)
    assert df["recall_test_DoS"].notna().all()


def test_variant_names(tmp_path: Path) -> None:
    make_report(tmp_path, "rf", 0, 0.8, 0.8, cap=False, lat=False, name="report_a.json")
    make_report(tmp_path, "rf", 0, 0.8, 0.8, cap=True, lat=False, name="report_b.json")
    make_report(tmp_path, "rf", 0, 0.8, 0.8, cap=True, lat=True, name="report_c.json")
    df = results.load_reports(tmp_path)
    assert sorted(df["variant"]) == ["base", "cap", "cap_lat"]
    rep = json.loads((tmp_path / "report_a.json").read_text())
    rep["use_dst_port"] = True
    (tmp_path / "report_d.json").write_text(json.dumps(rep))
    assert "dstport_base" in set(results.load_reports(tmp_path)["variant"])


def test_summary_means_and_stds(runs: Path) -> None:
    summary = results.summary_table(results.load_reports(runs))
    row = summary[(summary.variant == "cap_lat") & (summary.ablation == "ninguna") & (summary.model == "rf")]
    assert len(row) == 1
    row = row.iloc[0]
    vals = [0.85, 0.86, 0.87]
    assert row["n_seeds"] == 3
    assert row["val_ssp_macro_f1_mean"] == pytest.approx(np.mean(vals))
    assert row["val_ssp_macro_f1_std"] == pytest.approx(np.std(vals, ddof=1))
    assert row["test_ssp_macro_f1_mean"] == pytest.approx(np.mean(vals) - 0.02)
    assert len(summary) == 5  # 2 modelos x 2 variantes + 1 ablación


def test_old_reports_without_new_fields(tmp_path: Path) -> None:
    for i, m in enumerate(("rf", "cnn1d")):
        make_report(tmp_path, m, None, None, None, ablation=None, name=f"report_{m}.json")
    df = results.load_reports(tmp_path)
    assert len(df) == 2
    assert df["seed"].isna().all() and df["val_ssp_macro_f1"].isna().all()
    assert (df["ablation"] == "ninguna").all()
    summary = results.summary_table(df)
    # Sin semilla no hay semillas que contar: una cifra, sin desviación.
    assert len(summary) == 2 and (summary["n_seeds"] == 0).all() and (summary["n_informes"] == 1).all()
    assert summary["val_macro_f1_std"].isna().all()
    # Sin ssp, la elección usa val_macro_f1 y no rompe.
    assert results.select_by_validation(summary) is not None
    import warnings

    with warnings.catch_warnings():
        warnings.simplefilter("error")  # ni RuntimeWarning de numpy con informes antiguos
        results.write_report(df, tmp_path / "out")
    md = (tmp_path / "out" / "resultados.md").read_text(encoding="utf-8")
    assert "sin semilla" in md


def test_models_in_only_one_variant(runs: Path) -> None:
    for seed in range(3):
        make_report(runs / "E3" / f"s{seed}", "ft_transformer", seed, 0.9, 0.9,
                    name="report_ft_transformer_cap_lat.json")
    summary = results.summary_table(results.load_reports(runs))
    ft = summary[summary.model == "ft_transformer"]
    assert list(ft["variant"]) == ["cap_lat"]
    out = runs / "out"
    results.write_report(results.load_reports(runs), out)
    assert (out / "curvas_aprendizaje.png").stat().st_size > 0


def _summary(rows: list[tuple]) -> pd.DataFrame:
    return pd.DataFrame(
        rows, columns=["variant", "ablation", "model", "val_ssp_macro_f1_mean", "test_ssp_macro_f1_mean"]
    )


def test_selection_uses_validation_not_test() -> None:
    summary = _summary([
        ("cap_lat", "ninguna", "a", 0.90, 0.95),  # el mejor en test
        ("cap_lat", "ninguna", "b", 0.93, 0.80),  # el mejor en validación
        ("cap_lat", "sin_dropout", "c", 0.99, 0.99),  # ablación: no compite
    ])
    assert summary.loc[summary.test_ssp_macro_f1_mean.idxmax(), "model"] == "c"
    assert results.select_by_validation(summary)["model"] == "b"


def test_selection_ignores_test_columns() -> None:
    summary = _summary([
        ("cap_lat", "ninguna", "a", 0.90, 0.95),
        ("cap_lat", "ninguna", "b", 0.93, 0.80),
        ("cap_lat", "ninguna", "c", 0.93, 0.10),
    ])
    base = results.select_by_validation(summary)["model"]
    nan = summary.copy()
    nan["test_ssp_macro_f1_mean"] = np.nan
    flipped = summary.copy()
    flipped["test_ssp_macro_f1_mean"] = 1.0 - summary["test_ssp_macro_f1_mean"]
    dropped = summary.drop(columns=["test_ssp_macro_f1_mean"])
    assert results.select_by_validation(nan)["model"] == base
    assert results.select_by_validation(flipped)["model"] == base
    assert results.select_by_validation(dropped)["model"] == base
    # El empate de validación (b y c) se rompe sin test: igual con test cambiado.
    assert base == "b"


def test_selection_falls_back_to_val_macro_f1() -> None:
    summary = pd.DataFrame({
        "variant": ["cap", "cap"], "ablation": ["ninguna"] * 2, "model": ["a", "b"],
        "val_ssp_macro_f1_mean": [np.nan, np.nan], "val_macro_f1_mean": [0.9, 0.95],
    })
    assert results.select_by_validation(summary)["model"] == "b"


def test_selection_models_filter() -> None:
    summary = _summary([
        ("cap_lat", "ninguna", "rf", 0.97, 0.90),
        ("cap_lat", "ninguna", "cnn1d", 0.90, 0.85),
        ("cap_lat", "ninguna", "residual_mlp", 0.92, 0.80),
    ])
    assert results.select_by_validation(summary)["model"] == "rf"
    best_net = results.select_by_validation(summary, models=["residual_mlp", "cnn1d", "ft_transformer"])
    assert best_net["model"] == "residual_mlp"
    assert results.select_by_validation(summary, models=["nada"]) is None


def test_write_report_files(runs: Path) -> None:
    out = runs / "out"
    results.write_report(results.load_reports(runs), out)
    for name in ("resultados.md", "resumen.csv", "curvas_aprendizaje.png",
                 "comparacion_modelos.png", "ablacion.png"):
        assert (out / name).stat().st_size > 0, name
    md = (out / "resultados.md").read_text(encoding="utf-8")
    assert "estimación final, usada una sola vez" in md
    assert "Elegido por validación" in md
    assert "±" in md and "0,8" in md
    assert "macro-F1" in md and "semillas" in md and "sin superpaquetes" in md
    csv = pd.read_csv(out / "resumen.csv")
    assert "val_ssp_macro_f1_mean" in csv.columns


def test_no_ablation_skips_figure_and_says_so(tmp_path: Path) -> None:
    for seed in range(2):
        make_report(tmp_path / f"s{seed}", "cnn1d", seed, 0.8, 0.8)
    out = tmp_path / "out"
    results.write_report(results.load_reports(tmp_path), out)
    assert not (out / "ablacion.png").exists()
    assert (out / "comparacion_modelos.png").exists()
    assert "ablación" in (out / "resultados.md").read_text(encoding="utf-8")


def test_cli(runs: Path, capsys: pytest.CaptureFixture) -> None:
    out = runs / "cli"
    assert results.main(["--runs", str(runs), "--out", str(out)]) == 0
    assert (out / "resultados.md").exists()
    assert results.main(["--runs", str(runs / "no-hay"), "--out", str(out)]) == 1


# --- Ronda 2 ------------------------------------------------------------------------------


def _rows(*items) -> pd.DataFrame:
    """Resumen sintético: (variant, model, val_mean, val_std)."""
    return pd.DataFrame(
        [(v, "ninguna", m, 3, mean, std, 0.5) for v, m, mean, std in items],
        columns=["variant", "ablation", "model", "n_seeds", "val_ssp_macro_f1_mean", "val_ssp_macro_f1_std",
                 "test_ssp_macro_f1_mean"],
    )


def test_single_seed_std_is_nan(tmp_path: Path) -> None:
    make_report(tmp_path, "cnn1d", 0, 0.8, 0.8)
    summary = results.summary_table(results.load_reports(tmp_path))
    assert summary["n_seeds"].iloc[0] == 1
    assert np.isnan(summary["val_ssp_macro_f1_std"].iloc[0])


def test_variants_filter() -> None:
    summary = _rows(("base", "residual_mlp", 0.90, 0.001), ("cap_lat", "residual_mlp", 0.80, 0.001),
                    ("cap", "residual_mlp", 0.85, 0.001))
    assert results.select_by_validation(summary)["variant"] == "base"
    assert results.select_by_validation(summary, variants=["cap_lat", "cap"])["variant"] == "cap"
    assert results.select_by_validation(summary, variants=["nada"]) is None


def test_tie_within_noise_and_clear_win() -> None:
    tied = results.choose(_rows(("cap", "rf", 0.8720, 0.0003), ("base", "rf", 0.8718, 0.0002)))
    assert tied.tied and tied.second["variant"] == "base"
    assert tied.margin == pytest.approx(0.0002) and tied.noise == pytest.approx(0.0003)
    clear = results.choose(_rows(("cap", "rf", 0.90, 0.001), ("base", "rf", 0.80, 0.001)))
    assert not clear.tied
    assert results.choose(_rows(("cap", "rf", 0.9, 0.001))).second is None


def test_tie_sentence_in_markdown(tmp_path: Path) -> None:
    # rf: base y cap casi iguales (diferencia menor que la desviación entre semillas).
    for seed, noise in enumerate((-0.01, 0.0, 0.01)):
        make_report(tmp_path / f"a{seed}", "rf", seed, 0.80 + noise, 0.8, cap=False, lat=False, name="report_rf_a.json")
        make_report(tmp_path / f"b{seed}", "rf", seed, 0.801 + noise, 0.8, cap=True, lat=False, name="report_rf_b.json")
        make_report(tmp_path / f"c{seed}", "cnn1d", seed, 0.70 + noise, 0.7, name="report_cnn1d_c.json")
    out = tmp_path / "out"
    results.write_report(results.load_reports(tmp_path), out)
    md = (out / "resultados.md").read_text(encoding="utf-8")
    assert "Empate dentro del ruido entre semillas con rf (variante base)" in md.replace("empate", "Empate")
    # La red desplegable solo compite en cap_lat y lo explica (R7).
    assert "La mejor red desplegable" in md and "100 a 240 ms" in md and "--deploy-variants" in md


def test_deploy_variants_option(runs: Path) -> None:
    out = runs / "o1"
    assert results.main(["--runs", str(runs), "--out", str(out), "--deploy-variants", "cap"]) == 0
    md = (out / "resultados.md").read_text(encoding="utf-8")
    deploy = md.split("### La mejor red desplegable")[1].split("###")[0]
    assert "variante cap)" in deploy and "variante cap_lat)" not in deploy.split("Su test")[0].split("Elegido")[1]


def _ablation_runs(tmp_path: Path, ref_vals: dict, abl_vals: dict, ref_variant_other: bool = False) -> pd.DataFrame:
    for seed, v in ref_vals.items():
        make_report(tmp_path / f"r{seed}", "residual_mlp", seed, v, v, name="report_r.json")
        if ref_variant_other:  # "ninguna" de otra variante, mucho mejor: no debe usarse
            make_report(tmp_path / f"o{seed}", "residual_mlp", seed, v + 0.1, v + 0.1, cap=True, lat=False,
                        name="report_o.json")
    for seed, v in abl_vals.items():
        make_report(tmp_path / f"a{seed}", "residual_mlp", seed, v, v, ablation="sin_dropout", name="report_a.json")
    return results.load_reports(tmp_path)


def test_ablation_verdicts(tmp_path: Path) -> None:
    df = _ablation_runs(tmp_path, {0: 0.80, 1: 0.82, 2: 0.84}, {0: 0.60, 1: 0.62, 2: 0.64})
    tab = results.ablation_table(df)
    assert tab["veredicto"].iloc[0] == "empeora" and tab["delta_val"].iloc[0] == pytest.approx(-0.2)
    tmp2 = tmp_path / "x"
    df2 = _ablation_runs(tmp2, {0: 0.80, 1: 0.84, 2: 0.82}, {0: 0.82, 1: 0.80, 2: 0.83})
    assert results.ablation_table(df2)["veredicto"].iloc[0] == "sin diferencia clara"
    out = tmp2 / "out"
    results.write_report(df2, out)
    assert "sin diferencia clara" in (out / "resultados.md").read_text(encoding="utf-8")
    df3 = _ablation_runs(tmp_path / "y", {0: 0.80, 1: 0.82, 2: 0.84}, {0: 0.9, 1: 0.92, 2: 0.94})
    assert results.ablation_table(df3)["veredicto"].iloc[0] == "mejora"


def test_ablation_uses_same_variant_and_common_seeds(tmp_path: Path) -> None:
    # ninguna en cap_lat (s0-s2) y en cap (mejor); ablación solo en cap_lat y solo s0, s1.
    df = _ablation_runs(tmp_path, {0: 0.80, 1: 0.82, 2: 0.99}, {0: 0.70, 1: 0.72}, ref_variant_other=True)
    tab = results.ablation_table(df)
    assert len(tab) == 1 and tab["variant"].iloc[0] == "cap_lat"
    assert tab["n_comunes"].iloc[0] == 2
    assert tab["delta_val"].iloc[0] == pytest.approx(-0.10)  # s2 (0,99) no entra


def test_duplicate_seed_reports(tmp_path: Path) -> None:
    for seed in range(3):
        make_report(tmp_path / f"s{seed}", "rf", seed, 0.80 + 0.01 * seed, 0.8, name="report_rf.json")
    make_report(tmp_path / "zcopia", "rf", 0, 0.50, 0.5, name="report_rf.json")  # misma semilla 0, path mayor
    df = results.load_reports(tmp_path)
    summary = results.summary_table(df)
    assert summary["n_seeds"].iloc[0] == 3 and summary["n_informes"].iloc[0] == 3
    # Gana el de path mayor (zcopia): media de 0,50, 0,81 y 0,82.
    assert summary["val_ssp_macro_f1_mean"].iloc[0] == pytest.approx((0.50 + 0.81 + 0.82) / 3)
    out = tmp_path / "out"
    results.write_report(df, out)
    md = (out / "resultados.md").read_text(encoding="utf-8")
    assert "Avisos sobre los datos" in md and "semilla 0" in md


def test_unseeded_reports_not_counted_as_seeds(tmp_path: Path) -> None:
    make_report(tmp_path / "a", "rf", None, 0.8, 0.8, name="report_rf.json")
    make_report(tmp_path / "b", "rf", None, 0.9, 0.9, name="report_rf.json")
    summary = results.summary_table(results.load_reports(tmp_path))
    assert summary["n_seeds"].iloc[0] == 0 and summary["n_informes"].iloc[0] == 1
    assert np.isnan(summary["val_ssp_macro_f1_std"].iloc[0])
    # Con semilla y sin semilla en el mismo grupo: se ignoran los de sin semilla.
    make_report(tmp_path / "c", "rf", 0, 0.7, 0.7, name="report_rf.json")
    df = results.load_reports(tmp_path)
    assert results.summary_table(df)["val_ssp_macro_f1_mean"].iloc[0] == pytest.approx(0.7)
    assert any("sin semilla" in n for n in results.dedupe_reports(df)[1])


def test_common_mean_stops_at_shortest_history() -> None:
    hists = [[{"epoch": e, "train_loss": 1.0} for e in range(1, n + 1)] for n in (4, 6, 9)]
    x, mean = results.common_mean(hists, "train_loss")
    assert list(x) == [1, 2, 3, 4] and len(mean) == 4
    assert results.common_mean(hists, "val_loss") is None  # serie ausente (informes antiguos)


def test_learning_curves_different_lengths_and_old_reports(tmp_path: Path) -> None:
    import warnings

    for seed in range(3):
        make_report(tmp_path / f"s{seed}", "residual_mlp", seed, 0.8, 0.8, epochs=4 + 2 * seed, name="report_m.json")
    make_report(tmp_path / "viejo", "cnn1d", 0, 0.8, 0.8, val_loss=False, name="report_c.json")
    df = results.load_reports(tmp_path)
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        assert results.plot_learning_curves(df, tmp_path / "c.png")
    assert (tmp_path / "c.png").stat().st_size > 0
    assert "parada temprana" in results.CURVES_FOOT


# --- Ronda 3 ------------------------------------------------------------------------------


def test_choose_second_margin_tied_ignore_test_columns() -> None:
    summary = _rows(("cap", "rf", 0.8720, 0.0003), ("base", "rf", 0.8718, 0.0002), ("cap_lat", "rf", 0.80, 0.001))
    ref = results.choose(summary)
    for changed in (summary.assign(test_ssp_macro_f1_mean=np.nan),
                    summary.assign(test_ssp_macro_f1_mean=1.0 - summary["test_ssp_macro_f1_mean"]),
                    summary.assign(test_ssp_macro_f1_mean=[0.1, 0.9, 0.5]),
                    summary.drop(columns=["test_ssp_macro_f1_mean"])):
        c = results.choose(changed)
        assert c.best["variant"] == ref.best["variant"] and c.second["variant"] == ref.second["variant"]
        assert c.margin == ref.margin and c.noise == ref.noise and c.tied == ref.tied


def test_unknown_std_is_not_zero() -> None:
    summary = _rows(("cap_lat", "ft_transformer", 0.871, np.nan), ("cap_lat", "residual_mlp", 0.861, 0.004))
    c = results.choose(summary)
    assert c.unknown and not c.tied and c.noise == pytest.approx(0.004)
    summary2 = _rows(("a", "rf", 0.9, np.nan), ("b", "rf", 0.8, np.nan))
    assert results.choose(summary2).unknown


def _deploy_runs(tmp_path: Path) -> Path:
    for seed in range(3):
        make_report(tmp_path / f"r{seed}", "residual_mlp", seed, 0.86 + 0.002 * seed, 0.86, name="report_r.json")
        make_report(tmp_path / f"c{seed}", "cnn1d", seed, 0.78 + 0.002 * seed, 0.78, name="report_c.json")
        make_report(tmp_path / f"f{seed}", "rf", seed, 0.87 + 0.002 * seed, 0.87, name="report_f.json")
    make_report(tmp_path / "ft", "ft_transformer", 0, 0.90, 0.88, name="report_ft.json")  # 1 semilla, mejor en val
    return tmp_path


def test_deploy_models_excludes_ft_but_architecture_block_has_it(tmp_path: Path) -> None:
    runs = _deploy_runs(tmp_path)
    out = runs / "out"
    assert results.main(["--runs", str(runs), "--out", str(out)]) == 0
    md = (out / "resultados.md").read_text(encoding="utf-8")
    deploy = md.split("### La mejor red desplegable")[1].split("### Comparación")[0]
    assert "**residual_mlp (variante cap_lat)**" in deploy and "ft_transformer" not in deploy.split("Elegido")[1]
    arch = md.split("### Comparación de arquitecturas (cap_lat)")[1].split("##")[0]
    assert "**ft_transformer (variante cap_lat)**" in arch
    assert "no es desplegable" in arch and "0,34 ms" in arch and "93" in arch and "T3-revision" not in arch
    assert "Comparación provisional, no se puede decidir" in arch
    # Opción CLI: con ft en deploy-models sí compite.
    out2 = runs / "out2"
    assert results.main(["--runs", str(runs), "--out", str(out2), "--deploy-models", "residual_mlp,ft_transformer"]) == 0
    md2 = (out2 / "resultados.md").read_text(encoding="utf-8")
    assert "**ft_transformer (variante cap_lat)**" in md2.split("### La mejor red desplegable")[1].split("### Comparación")[0]


def test_figures_state_seed_counts(tmp_path: Path) -> None:
    runs = _deploy_runs(tmp_path)
    df = results.load_reports(runs)
    assert results._curve_title("ft_transformer", 1, "pérdida") == "ft_transformer (1 semilla): pérdida"
    assert results._curve_title("cnn1d", 3, "x").startswith("cnn1d (3 semillas)")
    out = runs / "out"
    results.write_report(df, out)
    for name in ("curvas_aprendizaje.png", "comparacion_modelos.png"):
        assert (out / name).stat().st_size > 0


def test_notes_for_unseeded_and_mixed_hyperparameters(tmp_path: Path) -> None:
    make_report(tmp_path / "a", "rf", None, 0.8, 0.8, name="report_rf.json")
    make_report(tmp_path / "b", "rf", None, 0.9, 0.9, name="report_rf.json")
    notes = results.dedupe_reports(results.load_reports(tmp_path))[1]
    assert any("2 informes sin semilla" in n and "se usa solo" in n for n in notes)
    for seed, lr in ((0, 1e-3), (1, 1e-4)):
        path = make_report(tmp_path / f"h{seed}", "cnn1d", seed, 0.8, 0.8, name="report_h.json")
        rep = json.loads(path.read_text())
        rep["lr"] = lr
        path.write_text(json.dumps(rep))
    notes = results.dedupe_reports(results.load_reports(tmp_path))[1]
    assert any("`lr`" in n for n in notes)


def test_ablation_header_names_real_metric(tmp_path: Path) -> None:
    for seed in range(2):
        make_report(tmp_path / f"r{seed}", "residual_mlp", seed, None, None, name="report_r.json")
        make_report(tmp_path / f"a{seed}", "residual_mlp", seed, None, None, ablation="sin_dropout",
                    name="report_a.json")
    out = tmp_path / "out"
    results.write_report(results.load_reports(tmp_path), out)
    md = (out / "resultados.md").read_text(encoding="utf-8")
    assert "Val macro-F1 (ablación)" in md and "Val macro-F1 ssp (ablación)" not in md
