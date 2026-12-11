"""Resultados agregados de la fase "rigor": tablas y figuras para la exposición.

Junta muchos `report_*.json` (modelos x variantes x semillas x ablaciones) en
tablas con media ± desviación entre semillas, hace la elección del modelo
SOLO con validación y dibuja las curvas de aprendizaje y las comparaciones.

Reglas de honestidad (son las de la materia: la prueba "se usa una sola vez; si
se vuelve a ajustar tras mirar la prueba, deja de ser una estimación honesta"):
- `select_by_validation` no lee ninguna columna de test, ni siquiera para
  desempatar.
- El test solo se muestra al final, como estimación del modelo ya elegido.

Uso:
    uv run python -m nids.results --runs runs --out results

Nombres: "ssp" = "sin superpaquetes" (métricas sin los flujos de más de 1514 B
por paquete, que el detector en vivo no puede ver igual que el dataset).
"""

from __future__ import annotations

import argparse
import json
import sys
import warnings
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import pandas as pd

from nids.config import CLASSES

# Mismo estilo que notebooks/explorar_dataset.ipynb y nids.explain.
TEXT, TEXT_MUTED, GRID = "#191919", "#666666", "#e6e6e6"
MODEL_COLORS = {
    "rf": "#666666",
    "residual_mlp": "#6a4c93",
    "cnn1d": "#8d6e63",
    "ft_transformer": "#2b6777",
}
# Colores de variantes y curvas: neutros, para no confundirlos con los colores de clase.
VARIANT_COLORS = {"base": "#9aa0a6", "cap": "#5f6b7a", "cap_lat": "#1f2d3d"}
_EXTRA_COLORS = ["#8e6bbf", "#b08968", "#4d908e", "#777777"]
CURVE_TRAIN, CURVE_VAL = "#455a64", "#7e57c2"
# Variantes que cumplen los requisitos de despliegue (ver la regla de elección en docs/dataset-howto.md).
DEPLOY_VARIANTS = ["cap_lat"]
# Redes desplegables: el FT-Transformer es ~93 veces más lento en CPU y no cabe en el presupuesto de vivo.
DEPLOY_MODELS = ["residual_mlp", "cnn1d"]
COST_TEXT = (
    "El FT-Transformer no es desplegable: en CPU tarda 0,34 ms por flujo frente a 0,004 ms de residual_mlp "
    "(unas 93 veces más lento, medido en CPU con lotes de flujos), y el detector en vivo, que va en CPU y con cola "
    "acotada, descartaría flujos durante un escaneo. Por eso solo se compara como arquitectura."
)
# Modelos que el detector en vivo puede cargar (son redes .pt).
NETWORKS = ["residual_mlp", "cnn1d", "ft_transformer"]
NO_ABLATION = "ninguna"
BASE_METRICS = [
    "val_macro_f1", "val_ssp_macro_f1", "test_macro_f1", "test_ssp_macro_f1",
    "best_epoch", "train_seconds", "n_params",
]
RECALL_COLS = [f"recall_{s}_{c}" for s in ("test", "val") for c in CLASSES]
METRICS = BASE_METRICS + RECALL_COLS
ID_COLS = ["model", "variant", "ablation", "seed", "path", "lr", "weight_decay"]


# --- Carga --------------------------------------------------------------------------


def _num(x) -> float:
    try:
        return float(x) if x is not None else float("nan")
    except (TypeError, ValueError):
        return float("nan")


def _variant(rep: dict) -> str:
    parts = (["cap"] if rep.get("cap_packet_size") else []) + (["lat"] if rep.get("augment_latency") else [])
    name = "_".join(parts) or "base"
    return ("dstport_" if rep.get("use_dst_port") else "") + name


def _row(rep: dict, path: Path) -> dict:
    val_ssp = rep.get("val_sin_superpaquetes") or {}
    test_ssp = rep.get("test_sin_superpaquetes") or {}
    val_f1 = rep.get("val_macro_f1")
    if val_f1 is None:
        val_f1 = (rep.get("val") or {}).get("macro_f1")
    row = {
        "model": rep["model"],
        "variant": _variant(rep),
        "ablation": rep.get("ablation") or NO_ABLATION,
        "seed": _num(rep.get("seed")),
        "path": str(path),
        "lr": _num(rep.get("lr")),
        "weight_decay": _num(rep.get("weight_decay")),
        "val_macro_f1": _num(val_f1),
        "val_ssp_macro_f1": _num(val_ssp.get("macro_f1")),
        "test_macro_f1": _num(rep.get("macro_f1")),
        "test_ssp_macro_f1": _num(test_ssp.get("macro_f1")),
        "best_epoch": _num(rep.get("best_epoch")),
        "train_seconds": _num(rep.get("train_seconds")),
        "n_params": _num(rep.get("n_params")),
        "history": rep.get("history") or [],
    }
    for split, block in (("test", test_ssp), ("val", val_ssp)):
        per_class = block.get("per_class") or {}
        for c in CLASSES:
            row[f"recall_{split}_{c}"] = _num((per_class.get(c) or {}).get("recall"))
    return row


def load_reports(root: str | Path) -> pd.DataFrame:
    """Una fila por `report_*.json` bajo `root` (recursivo), salvo `report_comparison*`.

    Todo sale del contenido del JSON; la carpeta solo se guarda en `path`.
    Tolera informes antiguos: sin `seed` (NaN), sin `ablation` ("ninguna") y
    sin `val_sin_superpaquetes` (NaN). `history` queda como lista (puede tener
    longitud distinta en cada fila). Los JSON ilegibles o sin `model` se saltan.
    """
    rows = []
    for path in sorted(Path(root).rglob("report_*.json")):
        if path.name.startswith("report_comparison"):
            continue
        try:
            rep = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if isinstance(rep, dict) and "model" in rep:
            rows.append(_row(rep, path))
    cols = ID_COLS + METRICS + ["history"]
    return pd.DataFrame(rows, columns=cols)


# --- Tablas y elección ------------------------------------------------------------------

_KEYS = ["variant", "ablation", "model"]


def _short(path: str) -> str:
    p = Path(path)
    return f"{p.parent.name}/{p.name}"


def dedupe_reports(df: pd.DataFrame) -> tuple[pd.DataFrame, list[str]]:
    """Deja un informe por (variante, ablación, modelo, semilla) y devuelve avisos.

    - Dos informes con la misma semilla: se queda el de `path` mayor (determinista).
    - Los informes sin semilla no cuentan como semillas: si el grupo tiene
      informes con semilla, se descartan; si no, queda uno solo (el de `path`
      mayor) y se muestra sin desviación.
    """
    notes: list[str] = []
    keep: list = []
    for key, g in df.groupby(_KEYS, sort=True):
        name = f"{key[2]} / {key[0]} / {key[1]}"
        seeded, unseeded = g[g["seed"].notna()], g[g["seed"].isna()]
        for seed, gs in seeded.groupby("seed", sort=True):
            gs = gs.sort_values("path")
            keep.append(gs.index[-1])
            if len(gs) > 1:
                notes.append(
                    f"{name}: hay {len(gs)} informes con la semilla {int(seed)} "
                    f"({', '.join(_short(p) for p in gs['path'])}); se usa solo `{_short(gs['path'].iloc[-1])}`."
                )
        if len(unseeded):
            unseeded = unseeded.sort_values("path")
            listed = ", ".join(f"`{_short(x)}`" for x in unseeded["path"])
            if len(seeded):
                notes.append(f"{name}: hay {len(unseeded)} informe(s) sin semilla ({listed}); se ignoran porque "
                             "hay informes con semilla.")
            else:
                keep.append(unseeded.index[-1])
                extra = f"hay {len(unseeded)} informes sin semilla ({listed}); se usa solo `{_short(unseeded['path'].iloc[-1])}`" \
                    if len(unseeded) > 1 else f"informe sin semilla (`{_short(unseeded['path'].iloc[-1])}`)"
                notes.append(f"{name}: {extra}; no cuenta como semilla y se muestra sin desviación.")
    kept = df.loc[sorted(keep)]
    for key, g in kept.groupby(_KEYS, sort=True):
        for col in ("lr", "weight_decay"):
            if g[col].dropna().nunique() > 1:
                notes.append(f"{key[2]} / {key[0]} / {key[1]}: los informes mezclan valores distintos de `{col}` "
                             f"({', '.join(str(v) for v in sorted(g[col].dropna().unique()))}); "
                             "no son comparables como semillas de un mismo experimento.")
    return kept, notes


def summary_table(df: pd.DataFrame) -> pd.DataFrame:
    """Por (variant, ablation, model): `n_seeds`, `n_informes` y `<métrica>_mean` / `<métrica>_std`.

    `n_seeds` cuenta semillas distintas (los informes sin semilla no cuentan).
    La desviación es la muestral (ddof=1, la de pandas): con una sola semilla
    queda NaN, porque una sola cifra no mide la variación entre semillas.
    Antes se quitan los informes repetidos (`dedupe_reports`).
    """
    if df.empty:
        return pd.DataFrame(columns=_KEYS + ["n_seeds", "n_informes"] + [f"{m}_{s}" for m in METRICS for s in ("mean", "std")])
    df, _ = dedupe_reports(df)
    g = df.groupby(_KEYS, sort=True)
    out = g["seed"].nunique().rename("n_seeds").to_frame()
    out["n_informes"] = g.size()
    for m in METRICS:
        out[f"{m}_mean"] = g[m].mean()
        out[f"{m}_std"] = g[m].std()
    return out.reset_index()


@dataclass
class Choice:
    """Resultado de `choose`: la fila elegida y la segunda, con el margen en validación."""

    best: pd.Series
    second: pd.Series | None
    key: str  # columna de validación usada, p. ej. "val_ssp_macro_f1_mean"
    margin: float  # media de la mejor menos media de la segunda (NaN si no hay segunda)
    noise: float  # la mayor de las dos desviaciones entre semillas
    tied: bool  # margen menor que el ruido entre semillas
    unknown: bool = False  # alguna desviación es desconocida (NaN: 1 semilla o ninguna): no se puede decidir


def choose(summary: pd.DataFrame, models: list[str] | None = None, variants: list[str] | None = None) -> Choice | None:
    """Elige por validación (ver `select_by_validation`) e informa de la segunda y del empate."""
    mask = summary["ablation"] == NO_ABLATION
    if models is not None:
        mask &= summary["model"].isin(models)
    if variants is not None:
        mask &= summary["variant"].isin(variants)
    # Solo columnas de validación: ninguna que contenga "test".
    val_only = summary.loc[mask, [c for c in summary.columns if "test" not in c]]
    if val_only.empty:
        return None
    key = "val_ssp_macro_f1_mean"
    if key not in val_only or val_only[key].isna().all():
        key = "val_macro_f1_mean"
    tie = "val_macro_f1_mean" if "val_macro_f1_mean" in val_only else key
    ranked = val_only.assign(_k=val_only[key].fillna(-np.inf), _t=val_only[tie].fillna(-np.inf))
    ranked = ranked.sort_values(["_k", "_t", "model", "variant"], ascending=[False, False, True, True])
    best = ranked.iloc[0]
    if len(ranked) < 2:
        return Choice(summary.loc[ranked.index[0]], None, key, float("nan"), float("nan"), False)
    second = ranked.iloc[1]
    std_col = key[: -len("_mean")] + "_std"
    margin = float(best[key] - second[key])
    if std_col not in ranked:
        noise, unknown = 0.0, False  # sin columnas de desviación: no hay información de ruido
    else:
        stds = [float(r[std_col]) for r in (best, second)]
        unknown = any(np.isnan(x) for x in stds)  # NaN = desconocida, no 0
        known = [x for x in stds if not np.isnan(x)]
        noise = max(known) if known else float("nan")
    tied = (not unknown) and margin < noise
    return Choice(summary.loc[ranked.index[0]], summary.loc[ranked.index[1]], key, margin, noise, tied, unknown)


def select_by_validation(
    summary: pd.DataFrame, models: list[str] | None = None, variants: list[str] | None = None
) -> pd.Series | None:
    """Fila elegida entre las de `ablation == "ninguna"`, mirando SOLO validación.

    Mayor media de `val_ssp_macro_f1` (o de `val_macro_f1` si aquella no existe
    o es NaN en todas). Si `models` o `variants` no son None, solo compiten esos
    modelos o variantes (p. ej. las redes de las variantes desplegables, porque
    el detector en vivo no carga el Random Forest). El desempate también usa
    solo validación (`val_macro_f1`) y después el nombre. Devuelve None si no
    hay candidatas.

    Para no poder leer test por accidente, la decisión se toma sobre una copia
    sin ninguna columna que contenga "test"; después se devuelve la fila
    completa (con sus cifras de test) para mostrarla.
    """
    c = choose(summary, models, variants)
    return None if c is None else c.best


def ablation_table(df: pd.DataFrame) -> pd.DataFrame:
    """Cada ablación frente a "ninguna" del mismo modelo y la misma variante, por semilla.

    Solo se comparan las semillas comunes (`n_comunes`); `delta_*` es la media
    de las diferencias por semilla (ablación menos referencia). El veredicto usa
    solo validación: "empeora" o "mejora" si |Δ| supera la desviación de la
    referencia y la de la ablación; si no, "sin diferencia clara".
    """
    cols = ["model", "variant", "ablation", "n_comunes", "val_abl", "val_abl_std", "val_ref", "val_ref_std",
            "delta_val", "delta_test", "veredicto", "val_col", "test_col"]
    if df.empty:
        return pd.DataFrame(columns=cols)
    df, _ = dedupe_reports(df)
    rows = []
    for (model, variant, abl), a in df[df["ablation"] != NO_ABLATION].groupby(["model", "variant", "ablation"]):
        ref = df[(df["model"] == model) & (df["variant"] == variant) & (df["ablation"] == NO_ABLATION)]
        a, ref = a[a["seed"].notna()].set_index("seed"), ref[ref["seed"].notna()].set_index("seed")
        common = sorted(set(a.index) & set(ref.index))
        a, ref = a.loc[common], ref.loc[common]
        use_ssp = len(common) and a["val_ssp_macro_f1"].notna().all() and ref["val_ssp_macro_f1"].notna().all()
        vcol = "val_ssp_macro_f1" if use_ssp else "val_macro_f1"
        use_t = len(common) and a["test_ssp_macro_f1"].notna().all() and ref["test_ssp_macro_f1"].notna().all()
        tcol = "test_ssp_macro_f1" if use_t else "test_macro_f1"
        n = len(common)
        row = {"model": model, "variant": variant, "ablation": abl, "n_comunes": n, "val_col": vcol, "test_col": tcol}
        if n:
            va, vr = a[vcol].astype(float), ref[vcol].astype(float)
            row.update(val_abl=va.mean(), val_abl_std=va.std(), val_ref=vr.mean(), val_ref_std=vr.std(),
                       delta_val=float((va - vr).mean()), delta_test=float((a[tcol].astype(float) - ref[tcol].astype(float)).mean()))
        else:
            row.update(val_abl=np.nan, val_abl_std=np.nan, val_ref=np.nan, val_ref_std=np.nan,
                       delta_val=np.nan, delta_test=np.nan)
        row["veredicto"] = _verdict(row["delta_val"], row["val_abl_std"], row["val_ref_std"])
        rows.append(row)
    return pd.DataFrame(rows, columns=cols)


def _verdict(delta: float, std_abl: float, std_ref: float) -> str:
    """"empeora"/"mejora" solo si |Δ| supera las dos desviaciones (hacen falta 2 semillas)."""
    if pd.isna(delta) or pd.isna(std_abl) or pd.isna(std_ref):
        return "sin diferencia clara"
    if abs(delta) > std_abl and abs(delta) > std_ref:
        return "mejora" if delta > 0 else "empeora"
    return "sin diferencia clara"


# --- Formato ---------------------------------------------------------------------------


def _fmt(mean, std=None, digits: int = 3) -> str:
    """'0,856 ± 0,004'; sin ± si no hay desviación; 'n/d' si no hay cifra."""
    if mean is None or pd.isna(mean):
        return "n/d"
    s = f"{mean:.{digits}f}".replace(".", ",")
    if std is not None and not pd.isna(std):
        s += f" ± {std:.{digits}f}".replace(".", ",")
    return s


def _cell(row: pd.Series, metric: str) -> str:
    return _fmt(row.get(f"{metric}_mean"), row.get(f"{metric}_std"))


def _delta(x) -> str:
    return "n/d" if pd.isna(x) else f"{x:+.3f}".replace(".", ",")


def _table(header: list[str], rows: list[list[str]]) -> str:
    lines = ["| " + " | ".join(header) + " |", "|" + "|".join("---" for _ in header) + "|"]
    lines += ["| " + " | ".join(r) + " |" for r in rows]
    return "\n".join(lines)


def _seeds_text(summary: pd.DataFrame) -> str:
    if summary.empty:
        return "sin corridas"
    lo, hi = int(summary["n_seeds"].min()), int(summary["n_seeds"].max())
    if hi == 0:
        return "sin semillas (informes sin campo seed)"
    return f"{lo}" if lo == hi else f"{lo} a {hi}"


# --- Figuras ---------------------------------------------------------------------------


def _pyplot():
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    plt.rcParams.update({
        "text.color": TEXT, "axes.labelcolor": TEXT_MUTED, "xtick.color": TEXT_MUTED,
        "ytick.color": TEXT, "axes.edgecolor": GRID, "axes.facecolor": "white",
        "figure.facecolor": "white", "axes.grid": True, "grid.color": GRID,
        "axes.axisbelow": True, "axes.spines.top": False, "axes.spines.right": False,
    })
    return plt


def _stack(histories: list[list[dict]], key: str) -> np.ndarray:
    """Matriz (semillas x épocas) con NaN donde una historia es más corta."""
    n = max(len(h) for h in histories)
    arr = np.full((len(histories), n), np.nan)
    for i, h in enumerate(histories):
        for j, rec in enumerate(h):
            arr[i, j] = _num(rec.get(key))
    return arr


def common_mean(histories: list[list[dict]], key: str) -> tuple[np.ndarray, np.ndarray] | None:
    """Media entre semillas de `key`, solo hasta la época de la historia MÁS CORTA.

    Más allá de esa época ya no están todas las semillas, y promediar las que
    quedan haría parecer aprendizaje lo que es un cambio de semillas.
    Devuelve (épocas, media) o None si la serie no existe (informes antiguos).
    """
    n = min(len(h) for h in histories)
    if n == 0:
        return None
    arr = _stack(histories, key)[:, :n]
    if np.isnan(arr).all():
        return None
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)
        return np.arange(1, n + 1), np.nanmean(arr, axis=0)


CURVES_FOOT = (
    "Línea fina: cada semilla. Línea gruesa: media, solo hasta la época de la semilla más corta. "
    "Cada semilla para en una época distinta por la parada temprana. Punto: época elegida de cada semilla "
    "(hueco si la red tiene una sola semilla)."
)


def _seeds_word(n: int) -> str:
    return "sin semilla" if n == 0 else f"{n} semilla" + ("" if n == 1 else "s")


def _curve_title(model: str, n: int, what: str) -> str:
    """Título de cada columna de las curvas, con el número de semillas de esa red."""
    return f"{model} ({_seeds_word(n)}): {what}"


def plot_learning_curves(df: pd.DataFrame, path: str | Path) -> bool:
    """Curvas de las redes de la variante `cap_lat` (o la primera con historia), sin ablación.

    Fila de arriba: `train_loss` y `val_loss` (la pérdida, que debe bajar).
    Fila de abajo: macro-F1 de validación. Cada semilla es una línea fina; la
    media (línea gruesa) solo llega hasta la historia más corta, porque cada
    semilla se detiene en una época distinta (parada temprana). El punto marca
    la época elegida de cada semilla (`best_epoch`, decidida con validación).
    El título de cada columna dice cuántas semillas tiene; con una sola no se
    habla de "media" y el punto es hueco. Devuelve False si no hay datos.
    """
    base = df[(df["ablation"] == NO_ABLATION) & (df["history"].map(len) > 0)]
    if base.empty:
        return False
    variants = list(base["variant"].unique())
    variant = "cap_lat" if "cap_lat" in variants else variants[0]
    base = base[base["variant"] == variant]
    models = sorted(base["model"].unique(), key=lambda m: (NETWORKS + [m]).index(m))
    plt = _pyplot()
    fig, axes = plt.subplots(2, len(models), figsize=(max(9.0, 5.2 * len(models)), 7.6), squeeze=False)
    for j, model in enumerate(models):
        sub = base[base["model"] == model]
        hist = list(sub["history"])
        n = len(hist)
        bests = sub["best_epoch"].to_numpy(float)
        panels = [
            (axes[0, j], [("train_loss", "Entrenamiento", CURVE_TRAIN, False), ("val_loss", "Validación", CURVE_VAL, True)],
             "Pérdida"),
            (axes[1, j], [("val_macro_f1", "Validación", CURVE_VAL, True)], "Macro-F1 de validación"),
        ]
        for ax, series, ylabel in panels:
            marked = False
            for key, label, color, mark in series:
                m = common_mean(hist, key)
                if m is None:
                    continue  # informes antiguos sin esta serie: no se dibuja ni sale en la leyenda
                if n > 1:
                    for h in hist:
                        ys = np.array([_num(r.get(key)) for r in h])
                        ax.plot(np.arange(1, len(ys) + 1), ys, color=color, lw=1, alpha=0.35)
                ax.plot(m[0], m[1], color=color, lw=2.4, label=f"{label} (media)" if n > 1 else label)
                if mark:
                    for h, b in zip(hist, bests):
                        ys = np.array([_num(r.get(key)) for r in h])
                        if not np.isnan(b) and 1 <= b <= len(ys) and not np.isnan(ys[int(b) - 1]):
                            ax.plot([b], [ys[int(b) - 1]], "o", color=color, ms=7, mew=1.5,
                                    mfc="white" if n == 1 else color, mec=color if n == 1 else "white",
                                    label=None if marked else "Época elegida" + (" (cada semilla)" if n > 1 else ""))
                            marked = True
            ax.set_xlabel("Época")
            ax.set_ylabel(ylabel)
            if ax.get_legend_handles_labels()[0]:
                ax.legend(frameon=False, fontsize=8)
        axes[0, j].set_title(_curve_title(model, n, "pérdida por época"), color=TEXT, fontsize=11)
        axes[1, j].set_title(_curve_title(model, n, "macro-F1 de validación por época"), color=TEXT, fontsize=11)
    fig.suptitle(f"Curvas de aprendizaje de cada red (variante {variant}, sin ablación)", color=TEXT, fontsize=13,
                 x=0.01, ha="left")
    fig.text(0.5, 0.005, CURVES_FOOT, ha="center", fontsize=8.5, color=TEXT_MUTED, wrap=True)
    fig.tight_layout(rect=(0, 0.04, 1, 0.96))
    fig.savefig(path, dpi=130, bbox_inches="tight")
    plt.close(fig)
    return True


def _pick(summary: pd.DataFrame, split: str) -> tuple[str, str]:
    """Métrica a dibujar: la 'sin superpaquetes' si hay datos; si no, la normal."""
    ssp = f"{split}_ssp_macro_f1"
    if f"{ssp}_mean" in summary and summary[f"{ssp}_mean"].notna().any():
        return ssp, "macro-F1 sin superpaquetes"
    return f"{split}_macro_f1", "macro-F1"


def _dotplot(summary: pd.DataFrame, xcol: str, seriescol: str, path: str | Path, title: str, xlabel: str,
             styles: dict) -> bool:
    """Dos paneles con el mismo eje Y (validación y test).

    Punto relleno con barra = media ± desviación (2 o más semillas). Punto hueco
    sin barra = una sola semilla (o ninguna): su variación no se puede medir, y
    no debe leerse como "muy estable". Cada punto lleva su `n=` de semillas.
    Los puntos de un mismo valor de X se centran entre las series que lo tienen.
    """
    if summary.empty:
        return False
    plt = _pyplot()
    xs = sorted(summary[xcol].unique(), key=lambda v: (v != NO_ABLATION, str(v)))
    series = sorted(summary[seriescol].unique())
    fig, axes = plt.subplots(1, 2, figsize=(6.5 * 2, 5.0), squeeze=False, sharey=True)
    width = 0.7 / max(1, len(series))
    for ax, (split, name) in zip(axes[0], (("val", "Validación"), ("test", "Test"))):
        col, metric_name = _pick(summary, split)
        for s in series:
            color, marker = styles[s]
            ax.plot([], [], marker, color=color, label=str(s))  # entrada de leyenda
        for i, xv in enumerate(xs):
            here = [s for s in series if len(summary[(summary[seriescol] == s) & (summary[xcol] == xv)])]
            for k, s in enumerate(here):
                r = summary[(summary[seriescol] == s) & (summary[xcol] == xv)].iloc[0]
                pos = i + (k - (len(here) - 1) / 2) * width
                color, marker = styles[s]
                n = int(r["n_seeds"])
                mean = r[f"{col}_mean"]
                if n >= 2 and pd.notna(r[f"{col}_std"]):
                    ax.errorbar([pos], [mean], yerr=[r[f"{col}_std"]], fmt=marker, color=color, capsize=3, lw=1.6)
                else:
                    ax.plot([pos], [mean], marker, color=color, mfc="white", mew=1.6)
                ax.annotate(f"n={n}", (pos, mean), textcoords="offset points", xytext=(7, 0), ha="left", va="center",
                            fontsize=7, color=TEXT_MUTED)
        ax.set_xticks(range(len(xs)))
        ax.set_xticklabels(xs, rotation=20, ha="right")
        ax.set_xlabel(xlabel)
        ax.set_ylabel(metric_name)
        ax.set_title(f"{name}: {metric_name}", color=TEXT, fontsize=11)
        ax.legend(frameon=False, fontsize=8)
    fig.suptitle(title, color=TEXT, fontsize=13, x=0.01, ha="left")
    fig.text(0.5, 0.005, "Punto relleno con barra: media ± desviación entre semillas (n = semillas, mínimo 2). "
             "Punto hueco: una sola semilla, su variación no se puede medir. Mismo eje vertical en los dos paneles.",
             ha="center", fontsize=8.5, color=TEXT_MUTED, wrap=True)
    fig.tight_layout(rect=(0, 0.04, 1, 0.95))
    fig.savefig(path, dpi=130, bbox_inches="tight")
    plt.close(fig)
    return True


def plot_model_comparison(summary: pd.DataFrame, path: str | Path) -> bool:
    """Media ± desviación por modelo y variante (sin ablación)."""
    sub = summary[summary["ablation"] == NO_ABLATION]
    variants = sorted(sub["variant"].unique())
    styles = {v: (VARIANT_COLORS.get(v, _EXTRA_COLORS[i % len(_EXTRA_COLORS)]), "o") for i, v in enumerate(variants)}
    return _dotplot(sub, "model", "variant", path, "Macro-F1 por modelo y variante de entrenamiento", "Modelo", styles)


def plot_ablation(summary: pd.DataFrame, path: str | Path) -> bool:
    """Media ± desviación por ablación; solo modelos con alguna ablación. False si no hay ninguna."""
    abl = summary[summary["ablation"] != NO_ABLATION]
    if abl.empty:
        return False
    keys = abl[["model", "variant"]].drop_duplicates()
    sub = summary.merge(keys, on=["model", "variant"])
    sub = sub.assign(serie=sub["model"] + " (" + sub["variant"] + ")")
    markers = ["o", "s", "^", "D"]
    variants = sorted(sub["variant"].unique())
    styles = {
        s: (MODEL_COLORS.get(m, "#444444"), markers[variants.index(v) % len(markers)])
        for s, m, v in sub[["serie", "model", "variant"]].drop_duplicates().itertuples(index=False)
    }
    return _dotplot(sub, "ablation", "serie", path, "Macro-F1 al quitar cada componente de la red (ablación)",
                    "Ablación", styles)


# --- Informe ----------------------------------------------------------------------------

VARIANT_TEXT = [
    ("base", "se entrena con los datos tal como vienen."),
    ("cap", "tope del tamaño de paquete a 1514 bytes, el máximo de una trama Ethernet. En el dataset CIC hay "
            "\"superpaquetes\" (paquetes mayores que eso, por la forma de capturar) que en vivo no existen."),
    ("cap_lat", "el tope anterior más un retraso de red simulado de 0,1 a 300 ms durante el entrenamiento, para que "
                "la red no dependa de tiempos que en vivo cambian."),
]
ABLATION_TEXT = [
    ("sin_pesos", "la función de pérdida no da más peso a las clases raras (PortScan, FuerzaBruta)."),
    ("sin_residual", "la red no tiene conexiones residuales (atajos que suman la entrada de un bloque a su salida)."),
    ("sin_batchnorm", "sin normalización por lotes (batchnorm), que estabiliza los valores entre capas."),
    ("sin_dropout", "sin dropout, que apaga neuronas al azar al entrenar para evitar que memorice."),
]


def _intro() -> str:
    variants = "\n".join(f"  - `{n}`: {t}" for n, t in VARIANT_TEXT)
    return f"""## Cómo leer estos resultados

- **Macro-F1**: nota de 0 a 1 que promedia, con el mismo peso, lo bien que se detecta cada clase (Benigno, PortScan, DoS, DDoS, FuerzaBruta). Como las clases de ataque son pocas frente al tráfico normal, la accuracy sola engaña; la macro-F1 no deja que una clase rara se pierda en el promedio.
- **Recall** (exhaustividad): de todos los flujos que eran de una clase, qué fracción detectó el modelo. Un recall de 0,90 en DoS significa que se escapa un 10 % de los DoS.
- **Sin superpaquetes**: el detector en vivo ve paquetes de hasta 1514 bytes, pero la captura del dataset tiene paquetes más grandes (superpaquetes) que no existen en la red real. Las cifras "sin superpaquetes" quitan esos flujos y son las más cercanas a lo que verá el detector. Las llamamos `ssp`.
- **Varias semillas**: entrenar una red usa números al azar (pesos iniciales, orden de los datos). Con otra semilla el resultado cambia un poco. Entrenamos varias veces y damos la **media ± desviación**: si dos modelos difieren menos que esa desviación, no se puede decir que uno sea mejor (lo llamamos empate dentro del ruido).
- **Variantes de entrenamiento**:
{variants}
  - el prefijo `dstport_` añade el puerto de destino como característica.
- **Validación y test**: el modelo y sus ajustes se **eligen con validación**. El test se mira **una sola vez**, al final, sobre lo ya elegido. Es la regla de la materia: *"Prueba: se usa una sola vez… Si se vuelve a ajustar tras mirar la prueba, deja de ser una estimación honesta"*. Por eso la elección de abajo no usa ninguna cifra de test.
"""


def _main_table(summary: pd.DataFrame) -> str:
    sub = summary[summary["ablation"] == NO_ABLATION]
    rows = [
        [r["variant"], r["model"], str(int(r["n_seeds"])), _cell(r, "val_macro_f1"), _cell(r, "val_ssp_macro_f1"),
         _cell(r, "test_macro_f1"), _cell(r, "test_ssp_macro_f1")]
        for _, r in sub.iterrows()
    ]
    head = ["Variante", "Modelo", "Semillas", "Val macro-F1", "Val macro-F1 ssp", "Test macro-F1", "Test macro-F1 ssp"]
    return _table(head, rows)


def _label(row: pd.Series) -> str:
    return f"{row['model']} (variante {row['variant']})"


def _choice_block(title: str, ch: Choice | None, note: str) -> str:
    """Bloque de una elección: elegido, segundo con margen y empate, y su test aparte."""
    if ch is None:
        return f"### {title}\n\n{note}\n\nNo hay candidatas.\n"
    row = ch.best
    name = "macro-F1 sin superpaquetes" if ch.key.startswith("val_ssp") else "macro-F1"
    n = int(row["n_seeds"])
    lines = [
        f"### {title}\n\n{note}\n",
        f"- Elegido por validación: **{_label(row)}**, con {_fmt(row[ch.key], row.get(ch.key[:-5] + '_std'))} "
        f"de {name} en validación ({_fmt(row[ch.key], digits=4)}; {n} semilla{'' if n == 1 else 's'}).",
    ]
    if ch.second is not None:
        sec = ch.second
        sec_text = f"{_label(sec)}, {_fmt(sec[ch.key], digits=4)}"
        if ch.tied:
            lines.append(
                f"- **Empate dentro del ruido entre semillas con {_label(sec)}**: la diferencia ({_fmt(ch.margin, digits=5)}) "
                f"es menor que la mayor desviación entre semillas ({_fmt(ch.noise, digits=5)}). "
                "No hay un ganador claro; se toma el primero solo por orden de validación."
            )
        elif ch.unknown:
            std_col = ch.key[:-5] + "_std"
            parts = []
            for r in (row, sec):
                sd = r.get(std_col)
                parts.append(f"{r['model']}: " + ("no se puede medir (" + _seeds_word(int(r["n_seeds"])) + ")"
                                                  if pd.isna(sd) else _fmt(sd, digits=4)))
            lines.append(f"- Segundo: {sec_text}. Ventaja: {_fmt(ch.margin, digits=4)}. Desviación entre semillas, "
                         f"{'; '.join(parts)}. **Comparación provisional, no se puede decidir**: hacen falta más semillas.")
        else:
            lines.append(f"- Segundo: {sec_text}. Ventaja del elegido: {_fmt(ch.margin, digits=4)} "
                         f"(mayor que la mayor desviación de los dos, {_fmt(ch.noise, digits=4)}).")
    lines.append(
        f"- Su test, **estimación final, usada una sola vez**: macro-F1 {_cell(row, 'test_macro_f1')}; "
        f"macro-F1 sin superpaquetes {_cell(row, 'test_ssp_macro_f1')}."
    )
    return "\n".join(lines) + "\n"


def _ablation_block(df: pd.DataFrame, have_fig: bool) -> str:
    tab = ablation_table(df)
    if tab.empty:
        return "## Ablación\n\nNo hay corridas de ablación en estos datos, así que no se genera `ablacion.png`.\n"
    present = set(tab["ablation"])
    explained = "\n".join(f"- `{n}`: {t}" for n, t in ABLATION_TEXT if n in present)
    rows = [
        [r["model"], r["variant"], r["ablation"], str(int(r["n_comunes"])), _fmt(r["val_abl"], r["val_abl_std"]),
         _fmt(r["val_ref"], r["val_ref_std"]), _delta(r["delta_val"]), _delta(r["delta_test"]), r["veredicto"]]
        for _, r in tab.iterrows()
    ]
    cols = set(tab["val_col"])
    vname = ("Val macro-F1 ssp" if cols == {"val_ssp_macro_f1"} else
             "Val macro-F1" if cols == {"val_macro_f1"} else "Val macro-F1 (ssp si hay)")
    head = ["Modelo", "Variante", "Ablación", "Semillas comunes", f"{vname} (ablación)", "Val (ninguna)",
            "Dif. val", "Dif. test", "Conclusión (con validación)"]
    text = (
        "## Ablación\n\nUna ablación quita un componente de la red para ver cuánto aportaba:\n\n" + explained + "\n\n"
        "Cada ablación se compara con `ninguna` del mismo modelo y la misma variante, **solo en las semillas que "
        "tienen las dos** (las cifras de la tabla son de esas semillas), y la diferencia es la media de las "
        "diferencias por semilla. Se dice \"empeora\" o \"mejora\" solo si la diferencia en validación supera la "
        "desviación de la referencia y la de la ablación; si no, \"sin diferencia clara\".\n\n"
        + _table(head, rows) + "\n"
    )
    if have_fig:
        text += "\nFigura: `ablacion.png`.\n"
    return text


def _recall_block(row: pd.Series | None, title: str) -> str:
    if row is None:
        return ""
    cells = [[c, _cell(row, f"recall_test_{c}")] for c in CLASSES]
    return (f"### {title}: {row['model']} (`{row['variant']}`)\n\n"
            + _table(["Clase", "Recall en test (ssp)"], cells) + "\n")


def build_markdown(df: pd.DataFrame, summary: pd.DataFrame, figs: dict[str, bool],
                   deploy_variants: list[str] | None = None, deploy_models: list[str] | None = None) -> str:
    deploy = DEPLOY_VARIANTS if deploy_variants is None else deploy_variants
    models = DEPLOY_MODELS if deploy_models is None else deploy_models
    best = choose(summary)
    best_net = choose(summary, models=models, variants=deploy)
    arch = choose(summary, models=NETWORKS, variants=deploy)
    _, notes = dedupe_reports(df) if len(df) else (df, [])
    dep = ", ".join(f"`{v}`" for v in deploy)
    dep_models = ", ".join(f"`{m}`" for m in models)
    parts = [
        "# Resultados del detector NIDS\n",
        f"Corridas leídas: {len(df)}. Semillas por punto: {_seeds_text(summary)}.\n",
        _intro(),
        "## Resultados por modelo (media ± desviación entre semillas)\n\n" + _main_table(summary) + "\n",
        "## Elección por validación\n",
        _choice_block("La mejor en general", best,
                      "Compiten todos los modelos y variantes, incluido el Random Forest (RF), sin restricción. "
                      "Se elige con la media de validación; no se mira ninguna cifra de test."),
        _choice_block(
            "La mejor red desplegable", best_net,
            "El detector en vivo (`nids.live`) solo carga redes (`.pt`), no el RF, y debe cumplir tres requisitos "
            "que se fijan antes de mirar el test: (1) tope de paquete, porque en vivo no hay superpaquetes; "
            "(2) robustez al retraso, porque la víctima puede tardar de 100 a 240 ms en responder (la validación de "
            "CIC no tiene retraso, así que no puede comprobarlo); (3) coste de inferencia en CPU dentro del "
            f"presupuesto de vivo. Por eso solo compiten las variantes {dep} (opción `--deploy-variants`) y las "
            f"redes {dep_models} (opción `--deploy-models`). Entre ellas se elige también solo con validación."),
        _choice_block(
            "Comparación de arquitecturas (" + ", ".join(deploy) + ")", arch,
            "Todas las redes, incluido `ft_transformer`, elegidas también solo por validación y con sus empates. "
            "Sirve para comparar arquitecturas, no para decidir qué se despliega. " + COST_TEXT),
        _ablation_block(df, figs.get("ablacion.png", False)),
        "## Recall por clase de los modelos elegidos\n",
        _recall_block(best.best if best else None, "Mejor en general"),
    ]
    if best_net is not None and (best is None or best_net.best["model"] != best.best["model"]
                                 or best_net.best["variant"] != best.best["variant"]):
        parts.append(_recall_block(best_net.best, "Mejor red desplegable"))
    if notes:
        parts.append("## Avisos sobre los datos\n\n" + "\n".join(f"- {n}" for n in notes) + "\n")
    notes_fig = {
        "curvas_aprendizaje.png": "pérdida y macro-F1 de validación por época, una columna por red. La pérdida de "
                                  "validación puede quedar por debajo de la de entrenamiento porque en el "
                                  "entrenamiento hay dropout y retraso simulado, y en validación no.",
        "comparacion_modelos.png": "macro-F1 por modelo y variante, validación y test.",
        "ablacion.png": "macro-F1 por ablación.",
    }
    fig_lines = [f"- `{n}`: {d}" if figs.get(n) else f"- `{n}`: no se generó (no hay datos)." for n, d in notes_fig.items()]
    parts.append("## Figuras\n\n" + "\n".join(fig_lines) + "\n")
    return "\n".join(p if p.endswith("\n") else p + "\n" for p in parts)


def write_report(df: pd.DataFrame, out: str | Path, deploy_variants: list[str] | None = None,
                 deploy_models: list[str] | None = None) -> dict[str, Path]:
    """Escribe `resultados.md`, `resumen.csv` y las figuras en `out`. Devuelve lo escrito."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    summary = summary_table(df)
    clean = dedupe_reports(df)[0] if len(df) else df  # las curvas usan los mismos informes que las tablas
    figs = {
        "curvas_aprendizaje.png": plot_learning_curves(clean, out / "curvas_aprendizaje.png"),
        "comparacion_modelos.png": plot_model_comparison(summary, out / "comparacion_modelos.png"),
        "ablacion.png": plot_ablation(summary, out / "ablacion.png"),
    }
    summary.to_csv(out / "resumen.csv", index=False)
    (out / "resultados.md").write_text(build_markdown(df, summary, figs, deploy_variants, deploy_models), encoding="utf-8")
    written = {"resultados.md": out / "resultados.md", "resumen.csv": out / "resumen.csv"}
    written.update({n: out / n for n, ok in figs.items() if ok})
    return written


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Tablas y figuras con los resultados de las corridas.")
    ap.add_argument("--runs", required=True, help="carpeta con los report_*.json (se busca recursivamente)")
    ap.add_argument("--out", required=True, help="carpeta de salida")
    ap.add_argument("--deploy-variants", default=",".join(DEPLOY_VARIANTS),
                    help="variantes que cumplen los requisitos de despliegue (ver la regla de elección en docs/dataset-howto.md), separadas por comas")
    ap.add_argument("--deploy-models", default=",".join(DEPLOY_MODELS),
                    help="redes desplegables en vivo (coste de inferencia; ver la regla de elección en docs/dataset-howto.md), separadas por comas")
    args = ap.parse_args(argv)
    df = load_reports(args.runs)
    if df.empty:
        print(f"No hay report_*.json en {args.runs}", file=sys.stderr)
        return 1
    deploy = [v.strip() for v in args.deploy_variants.split(",") if v.strip()]
    for note in dedupe_reports(df)[1]:
        print(f"AVISO: {note}", file=sys.stderr)
    deploy_models = [m.strip() for m in args.deploy_models.split(",") if m.strip()]
    for name, path in write_report(df, args.out, deploy, deploy_models).items():
        print(f"{name}: {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
