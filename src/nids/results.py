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
from pathlib import Path

import numpy as np
import pandas as pd

from nids.config import CLASSES

# Mismo estilo que notebooks/explorar_dataset.ipynb y nids.explain.
TEXT, TEXT_MUTED, GRID = "#191919", "#666666", "#e6e6e6"
MODEL_COLORS = {
    "rf": "#666666",
    "residual_mlp": "#257de0",
    "cnn1d": "#f47230",
    "ft_transformer": "#00b894",
}
_EXTRA_COLORS = ["#f2a600", "#ee7fac", "#8e44ad", "#34495e"]
# Modelos que el detector en vivo puede cargar (son redes .pt).
NETWORKS = ["residual_mlp", "cnn1d", "ft_transformer"]
NO_ABLATION = "ninguna"
BASE_METRICS = [
    "val_macro_f1", "val_ssp_macro_f1", "test_macro_f1", "test_ssp_macro_f1",
    "best_epoch", "train_seconds", "n_params",
]
RECALL_COLS = [f"recall_{s}_{c}" for s in ("test", "val") for c in CLASSES]
METRICS = BASE_METRICS + RECALL_COLS
ID_COLS = ["model", "variant", "ablation", "seed", "path"]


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


def summary_table(df: pd.DataFrame) -> pd.DataFrame:
    """Por (variant, ablation, model): `n_seeds` y `<métrica>_mean` / `<métrica>_std`.

    La desviación es la muestral (ddof=1, la de pandas): con una sola semilla
    queda NaN, porque una sola cifra no mide la variación entre semillas.
    """
    keys = ["variant", "ablation", "model"]
    if df.empty:
        return pd.DataFrame(columns=keys + ["n_seeds"] + [f"{m}_{s}" for m in METRICS for s in ("mean", "std")])
    g = df.groupby(keys, sort=True)
    out = g.size().rename("n_seeds").to_frame()
    for m in METRICS:
        out[f"{m}_mean"] = g[m].mean()
        out[f"{m}_std"] = g[m].std()
    return out.reset_index()


def select_by_validation(summary: pd.DataFrame, models: list[str] | None = None) -> pd.Series | None:
    """Fila elegida entre las de `ablation == "ninguna"`, mirando SOLO validación.

    Mayor media de `val_ssp_macro_f1` (o de `val_macro_f1` si aquella no existe
    o es NaN en todas). Si `models` no es None, solo compiten esos modelos
    (p. ej. las redes, porque el detector en vivo no carga el Random Forest).
    El desempate también usa solo validación (`val_macro_f1`) y después el
    nombre, para que sea determinista. Devuelve None si no hay candidatas.

    Para no poder leer test por accidente, la decisión se toma sobre una copia
    sin ninguna columna que contenga "test"; después se devuelve la fila
    completa (con sus cifras de test) para mostrarla.
    """
    mask = summary["ablation"] == NO_ABLATION
    if models is not None:
        mask &= summary["model"].isin(models)
    val_only = summary.loc[mask, [c for c in summary.columns if "test" not in c]]
    if val_only.empty:
        return None
    key = "val_ssp_macro_f1_mean"
    if key not in val_only or val_only[key].isna().all():
        key = "val_macro_f1_mean"
    tie = "val_macro_f1_mean" if "val_macro_f1_mean" in val_only else key
    ranked = val_only.assign(_k=val_only[key].fillna(-np.inf), _t=val_only[tie].fillna(-np.inf))
    ranked = ranked.sort_values(["_k", "_t", "model", "variant"], ascending=[False, False, True, True])
    return summary.loc[ranked.index[0]]


# --- Formato ---------------------------------------------------------------------------


def _fmt(mean, std=None) -> str:
    """'0,856 ± 0,004'; sin ± si no hay desviación; 'n/d' si no hay cifra."""
    if mean is None or pd.isna(mean):
        return "n/d"
    s = f"{mean:.3f}".replace(".", ",")
    if std is not None and not pd.isna(std):
        s += f" ± {std:.3f}".replace(".", ",")
    return s


def _cell(row: pd.Series, metric: str) -> str:
    return _fmt(row.get(f"{metric}_mean"), row.get(f"{metric}_std"))


def _delta(a, b) -> str:
    if pd.isna(a) or pd.isna(b):
        return "n/d"
    return f"{a - b:+.3f}".replace(".", ",")


def _table(header: list[str], rows: list[list[str]]) -> str:
    lines = ["| " + " | ".join(header) + " |", "|" + "|".join("---" for _ in header) + "|"]
    lines += ["| " + " | ".join(r) + " |" for r in rows]
    return "\n".join(lines)


def _seeds_text(summary: pd.DataFrame) -> str:
    if summary.empty:
        return "sin corridas"
    lo, hi = int(summary["n_seeds"].min()), int(summary["n_seeds"].max())
    n = f"{lo}" if lo == hi else f"{lo} a {hi}"
    return f"{n} semilla" + ("" if hi == 1 else "s") + " por modelo"


def _model_color(model: str, extra: dict) -> str:
    if model in MODEL_COLORS:
        return MODEL_COLORS[model]
    if model not in extra:
        extra[model] = _EXTRA_COLORS[len(extra) % len(_EXTRA_COLORS)]
    return extra[model]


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


def plot_learning_curves(df: pd.DataFrame, path: str | Path) -> bool:
    """Curvas de las redes de la variante `cap_lat` (o la primera con historia), sin ablación.

    Fila de arriba: `train_loss` y `val_loss` (la pérdida, que debe bajar).
    Fila de abajo: macro-F1 de validación. Línea = media de las semillas;
    banda = mínimo y máximo. La línea vertical es la época elegida (mediana de
    `best_epoch`, que se decide con validación). Devuelve False si no hay datos.
    """
    base = df[(df["ablation"] == NO_ABLATION) & (df["history"].map(len) > 0)]
    if base.empty:
        return False
    variants = list(base["variant"].unique())
    variant = "cap_lat" if "cap_lat" in variants else variants[0]
    base = base[base["variant"] == variant]
    models = sorted(base["model"].unique(), key=lambda m: (NETWORKS + [m]).index(m))
    plt = _pyplot()
    fig, axes = plt.subplots(2, len(models), figsize=(5.2 * len(models), 7.2), squeeze=False)
    n_seeds = int(base.groupby("model").size().max())
    for j, model in enumerate(models):
        sub = base[base["model"] == model]
        hist = list(sub["history"])
        best = np.nanmedian(sub["best_epoch"].to_numpy(float)) if sub["best_epoch"].notna().any() else None
        panels = [
            (axes[0, j], [("train_loss", "Entrenamiento", "#257de0"), ("val_loss", "Validación", "#f47230")],
             "Pérdida"),
            (axes[1, j], [("val_macro_f1", "Validación", "#00b894")], "Macro-F1 de validación"),
        ]
        for ax, series, ylabel in panels:
            for key, label, color in series:
                arr = _stack(hist, key)
                x = np.arange(1, arr.shape[1] + 1)
                with np.errstate(all="ignore"):
                    mean = np.nanmean(arr, axis=0)
                    lo, hi = np.nanmin(arr, axis=0), np.nanmax(arr, axis=0)
                ax.plot(x, mean, color=color, lw=2, label=label)
                ax.fill_between(x, lo, hi, color=color, alpha=0.18, lw=0)
            if best is not None:
                ax.axvline(best, color=TEXT_MUTED, ls="--", lw=1.2, label=f"Época elegida ({best:g})")
            ax.set_xlabel("Época")
            ax.set_ylabel(ylabel)
            ax.legend(frameon=False, fontsize=8)
        axes[0, j].set_title(f"{model}: pérdida por época", color=TEXT, fontsize=11)
        axes[1, j].set_title(f"{model}: macro-F1 de validación por época", color=TEXT, fontsize=11)
    fig.suptitle(f"Curvas de aprendizaje de cada red (variante {variant}, sin ablación)", color=TEXT, fontsize=13)
    fig.text(0.5, 0.005, f"Línea: media de las semillas. Banda: mínimo y máximo. Semillas por red: {n_seeds}.",
             ha="center", fontsize=9, color=TEXT_MUTED)
    fig.tight_layout(rect=(0, 0.03, 1, 0.96))
    fig.savefig(path, dpi=130)
    plt.close(fig)
    return True


def _pick(summary: pd.DataFrame, split: str) -> tuple[str, str]:
    """Métrica a dibujar: la 'sin superpaquetes' si hay datos; si no, la normal."""
    ssp = f"{split}_ssp_macro_f1"
    if f"{ssp}_mean" in summary and summary[f"{ssp}_mean"].notna().any():
        return ssp, "macro-F1 sin superpaquetes"
    return f"{split}_macro_f1", "macro-F1"


def _dotplot(summary: pd.DataFrame, xcol: str, seriescol: str, path: str | Path, title: str, xlabel: str) -> bool:
    """Un panel (validación) y otro (test): punto = media, barra = ± desviación."""
    if summary.empty:
        return False
    plt = _pyplot()
    xs = sorted(summary[xcol].unique(), key=lambda v: (v != NO_ABLATION, str(v)))
    series = sorted(summary[seriescol].unique())
    extra: dict = {}
    fig, axes = plt.subplots(1, 2, figsize=(6.5 * 2, 4.8), squeeze=False)
    width = 0.7 / max(1, len(series))
    for ax, (split, name) in zip(axes[0], (("val", "Validación"), ("test", "Test"))):
        col, metric_name = _pick(summary, split)
        for k, s in enumerate(series):
            sub = summary[summary[seriescol] == s]
            pos, mean, std = [], [], []
            for i, xv in enumerate(xs):
                r = sub[sub[xcol] == xv]
                if len(r):
                    pos.append(i + (k - (len(series) - 1) / 2) * width)
                    mean.append(r[f"{col}_mean"].iloc[0])
                    std.append(r[f"{col}_std"].iloc[0])
            std = np.nan_to_num(np.array(std, dtype=float))
            color = _model_color(s, extra) if seriescol == "model" else _EXTRA_COLORS[k % len(_EXTRA_COLORS)]
            ax.errorbar(pos, mean, yerr=std, fmt="o", color=color, capsize=3, lw=1.6, label=str(s))
        ax.set_xticks(range(len(xs)))
        ax.set_xticklabels(xs, rotation=20, ha="right")
        ax.set_xlabel(xlabel)
        ax.set_ylabel(metric_name)
        ax.set_title(f"{name}: {metric_name}", color=TEXT, fontsize=11)
        ax.legend(frameon=False, fontsize=8)
    fig.suptitle(title, color=TEXT, fontsize=13)
    fig.text(0.5, 0.005, f"Punto: media. Barra: ± desviación entre semillas ({_seeds_text(summary)}).",
             ha="center", fontsize=9, color=TEXT_MUTED)
    fig.tight_layout(rect=(0, 0.03, 1, 0.95))
    fig.savefig(path, dpi=130)
    plt.close(fig)
    return True


def plot_model_comparison(summary: pd.DataFrame, path: str | Path) -> bool:
    """Media ± desviación por modelo y variante (sin ablación)."""
    sub = summary[summary["ablation"] == NO_ABLATION]
    return _dotplot(sub, "model", "variant", path, "Macro-F1 por modelo y variante de entrenamiento", "Modelo")


def plot_ablation(summary: pd.DataFrame, path: str | Path) -> bool:
    """Media ± desviación por ablación; solo modelos con alguna ablación. False si no hay ninguna."""
    abl = summary[summary["ablation"] != NO_ABLATION]
    if abl.empty:
        return False
    keys = abl[["model", "variant"]].drop_duplicates()
    sub = summary.merge(keys, on=["model", "variant"])
    sub = sub.assign(serie=sub["model"] + " (" + sub["variant"] + ")")
    return _dotplot(sub, "ablation", "serie", path, "Macro-F1 al quitar cada componente de la red (ablación)",
                    "Ablación")


# --- Informe ----------------------------------------------------------------------------


def _intro() -> str:
    return """## Cómo leer estos resultados

- **Macro-F1**: nota de 0 a 1 que promedia, con el mismo peso, lo bien que se detecta cada clase (Benigno, PortScan, DoS, DDoS, FuerzaBruta). Como las clases de ataque son pocas frente al tráfico normal, la accuracy sola engaña; la macro-F1 no deja que una clase rara se pierda en el promedio.
- **Recall** (exhaustividad): de todos los flujos que eran de una clase, qué fracción detectó el modelo. Un recall de 0,90 en DoS significa que se escapa un 10 % de los DoS.
- **Sin superpaquetes**: el detector en vivo ve paquetes de hasta 1514 bytes, pero la captura del dataset tiene paquetes más grandes (superpaquetes) que no existen en la red real. Las cifras "sin superpaquetes" quitan esos flujos y son las más cercanas a lo que verá el detector. Las llamamos `ssp`.
- **Varias semillas**: entrenar una red usa números al azar (pesos iniciales, orden de los datos). Con otra semilla el resultado cambia un poco. Entrenamos varias veces y damos la **media ± desviación**: si dos modelos difieren menos que esa desviación, no se puede decir que uno sea mejor.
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


def _choice_block(title: str, row: pd.Series | None, note: str) -> str:
    if row is None:
        return f"### {title}\n\nNo hay candidatas.\n"
    key = "val_ssp_macro_f1" if pd.notna(row.get("val_ssp_macro_f1_mean")) else "val_macro_f1"
    name = "macro-F1 sin superpaquetes" if key == "val_ssp_macro_f1" else "macro-F1"
    n = int(row["n_seeds"])
    return (
        f"### {title}\n\n{note}\n\n"
        f"- Elegido por validación: **{row['model']}**, variante `{row['variant']}`, "
        f"con {_cell(row, key)} de {name} en validación ({n} semilla{'' if n == 1 else 's'}).\n"
        f"- Su test, **estimación final, usada una sola vez**: "
        f"macro-F1 {_cell(row, 'test_macro_f1')}; macro-F1 sin superpaquetes {_cell(row, 'test_ssp_macro_f1')}.\n"
    )


def _ablation_block(summary: pd.DataFrame, have_fig: bool) -> str:
    abl = summary[summary["ablation"] != NO_ABLATION]
    if abl.empty:
        return "## Ablación\n\nNo hay corridas de ablación en estos datos, así que no se genera `ablacion.png`.\n"
    rows = []
    for _, r in abl.iterrows():
        ref = summary[(summary["model"] == r["model"]) & (summary["variant"] == r["variant"])
                      & (summary["ablation"] == NO_ABLATION)]
        ref = ref.iloc[0] if len(ref) else None
        g = (lambda c: ref[f"{c}_mean"]) if ref is not None else (lambda c: float("nan"))
        rows.append([
            r["model"], r["variant"], r["ablation"], str(int(r["n_seeds"])),
            _cell(r, "val_ssp_macro_f1"), _delta(r["val_ssp_macro_f1_mean"], g("val_ssp_macro_f1")),
            _cell(r, "test_ssp_macro_f1"), _delta(r["test_ssp_macro_f1_mean"], g("test_ssp_macro_f1")),
        ])
    head = ["Modelo", "Variante", "Ablación", "Semillas", "Val macro-F1 ssp", "Dif. frente a ninguna",
            "Test macro-F1 ssp", "Dif. frente a ninguna"]
    text = (
        "## Ablación\n\nUna ablación quita un componente de la red (residual, batchnorm, dropout o pesos por clase) "
        "para ver cuánto aportaba. La diferencia es respecto a `ninguna` en el mismo modelo y variante; "
        "negativa quiere decir que quitarlo empeora.\n\n" + _table(head, rows) + "\n"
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


def build_markdown(df: pd.DataFrame, summary: pd.DataFrame, figs: dict[str, bool]) -> str:
    best = select_by_validation(summary)
    best_net = select_by_validation(summary, models=NETWORKS)
    parts = [
        "# Resultados del detector NIDS\n",
        f"Corridas leídas: {len(df)}. Escala: {_seeds_text(summary)}.\n",
        _intro(),
        "## Resultados por modelo (media ± desviación entre semillas)\n\n" + _main_table(summary) + "\n",
        "## Elección por validación\n",
        _choice_block("La mejor en general", best,
                      "Compiten todos los modelos, incluido el Random Forest (RF). Se elige con la media de validación; "
                      "no se mira ninguna cifra de test."),
        _choice_block("La mejor red (la desplegable)", best_net,
                      "El detector en vivo (`nids.live`) solo carga redes (`.pt`), no el RF. Por eso se elige aparte "
                      "entre `residual_mlp`, `cnn1d` y `ft_transformer`, también solo con validación."),
        _ablation_block(summary, figs.get("ablacion.png", False)),
        "## Recall por clase del modelo elegido\n",
        _recall_block(best, "Mejor en general"),
    ]
    if best_net is not None and (best is None or best_net["model"] != best["model"]
                                 or best_net["variant"] != best["variant"]):
        parts.append(_recall_block(best_net, "Mejor red"))
    parts.append("## Figuras\n")
    notes = {
        "curvas_aprendizaje.png": "pérdida y macro-F1 de validación por época, una columna por red.",
        "comparacion_modelos.png": "macro-F1 por modelo y variante, validación y test.",
        "ablacion.png": "macro-F1 por ablación.",
    }
    for name, desc in notes.items():
        parts.append(f"- `{name}`: {desc}" if figs.get(name) else f"- `{name}`: no se generó (no hay datos).")
    return "\n".join(p if p.endswith("\n") else p + "\n" for p in parts)


def write_report(df: pd.DataFrame, out: str | Path) -> dict[str, Path]:
    """Escribe `resultados.md`, `resumen.csv` y las figuras en `out`. Devuelve lo escrito."""
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    summary = summary_table(df)
    figs = {
        "curvas_aprendizaje.png": plot_learning_curves(df, out / "curvas_aprendizaje.png"),
        "comparacion_modelos.png": plot_model_comparison(summary, out / "comparacion_modelos.png"),
        "ablacion.png": plot_ablation(summary, out / "ablacion.png"),
    }
    summary.to_csv(out / "resumen.csv", index=False)
    (out / "resultados.md").write_text(build_markdown(df, summary, figs), encoding="utf-8")
    written = {"resultados.md": out / "resultados.md", "resumen.csv": out / "resumen.csv"}
    written.update({n: out / n for n, ok in figs.items() if ok})
    return written


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Tablas y figuras con los resultados de las corridas.")
    ap.add_argument("--runs", required=True, help="carpeta con los report_*.json (se busca recursivamente)")
    ap.add_argument("--out", required=True, help="carpeta de salida")
    args = ap.parse_args(argv)
    df = load_reports(args.runs)
    if df.empty:
        print(f"No hay report_*.json en {args.runs}", file=sys.stderr)
        return 1
    for name, path in write_report(df, args.out).items():
        print(f"{name}: {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
