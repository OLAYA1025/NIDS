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
    assert len(summary) == 2 and (summary["n_seeds"] == 1).all()
    # Sin ssp, la elección usa val_macro_f1 y no rompe.
    assert results.select_by_validation(summary) is not None
    results.write_report(df, tmp_path / "out")
    assert (tmp_path / "out" / "resultados.md").stat().st_size > 0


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
