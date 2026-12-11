"""Interpretabilidad del NIDS: en qué features se apoya cada decisión de una red.

Método: *gradientes integrados* (Sundararajan, Taly y Yan, "Axiomatic
Attribution for Deep Networks", ICML 2017). Para explicar un flujo se parte de
un *punto de partida* (aquí el flujo "medio" del entrenamiento, que tras el
z-score es el vector de ceros) y se camina en línea recta hasta el flujo real
en `steps` pasos. En cada paso se calcula el gradiente (la derivada) del
*logit* de la clase respecto a cada feature de entrada: dice cuánto subiría la
puntuación de la clase si esa feature subiera un poco. La atribución de una
feature es su gradiente medio a lo largo del camino multiplicado por cuánto se
movió esa feature. Se cumple la *completitud*: la suma de las atribuciones es
igual a logit(flujo) - logit(punto de partida).

El *logit* es la puntuación cruda que da la red a cada clase, antes de
convertirla en probabilidad con softmax.

Aviso: una atribución dice en qué se apoya el MODELO, no qué causa el ataque.

CLI:
    uv run python -m nids.explain --model artifacts/best_cap.pt \\
        --compare artifacts/best_cap_lat.pt --processed data/processed --out explicacion
"""

from __future__ import annotations

import argparse
import re
import sys
from collections.abc import Sequence
from pathlib import Path

import numpy as np
import pandas as pd
import torch
from torch import nn

from nids.config import CLASSES
from nids.dataset import load_splits
from nids.features import to_feature_matrix
from nids.labeling import load_schedule
from nids.models import PREDICT_BATCH, Artifact, _predict_logits, load_artifact
from nids.train import GAP_S, TRAIN_FRAC, VAL_FRAC_OF_TRAIN, _label_indices, split_train_val, subsample_per_class

# Mismo color por clase que en notebooks/explorar_dataset.ipynb.
CLASS_COLORS = {
    "Benigno": "#257de0",
    "PortScan": "#f47230",
    "DoS": "#00b894",
    "DDoS": "#f2a600",
    "FuerzaBruta": "#ee7fac",
}
TEXT, TEXT_MUTED, GRID = "#191919", "#666666", "#e6e6e6"
# Con gradientes, la memoria de una pasada es mucho mayor que sin ellos (hay que
# guardar las activaciones). Para las redes con `predict_batch` (el
# FT-Transformer, cuya atención crece con el cuadrado de la secuencia) se usa
# esa fracción de su lote de predicción como máximo de entradas por pasada.
GRAD_BATCH_FRACTION = 4


# --- Gradientes integrados ------------------------------------------------------


def integrated_gradients(
    model: nn.Module,
    Z,
    target,
    baseline=None,
    steps: int = 64,
    batch_size: int = 4096,
) -> np.ndarray:
    """Atribución por gradientes integrados del logit de `target`. Forma (n, n_features).

    - `Z`: entrada ya preprocesada (n, n_features), ver `model_inputs`.
    - `target`: índice de clase (el mismo para todas las filas) o un array con
      uno por fila. El objetivo es el logit de esa clase, no la probabilidad.
    - `baseline`: punto de partida; un vector (n_features,) o una matriz como
      `Z`. Por defecto ceros: tras el z-score, la media del train.
    - `steps`: número de puntos del camino. Se usa la regla del punto medio de
      Riemann (alfa = (k + 0.5) / steps), que aproxima la integral con más
      precisión que los extremos.
    - `batch_size`: máximo de entradas INTERPOLADAS por pasada (filas x pasos,
      no filas). Cada fila se evalúa en `steps` puntos, así que un lote de b
      filas son b * steps entradas. Si el modelo define `predict_batch` (el
      FT-Transformer, 60 tokens por entrada) el tope baja a
      `predict_batch // GRAD_BATCH_FRACTION`, porque con gradientes hay que
      guardar las activaciones y la memoria es mucho mayor que al predecir.
      Si `steps` supera el tope, los pasos de una fila también se parten.

    El modelo se evalúa en `eval` y solo se deriva respecto a la entrada: no se
    calculan ni acumulan gradientes de los parámetros. Al terminar el modelo
    queda como estaba (modo de entrenamiento y `requires_grad` incluidos).
    """
    Z = np.asarray(Z, dtype=np.float32)
    if Z.ndim != 2:
        raise ValueError(f"Z debe tener forma (n, n_features); recibido {Z.shape}")
    n, f = Z.shape
    base = np.zeros((n, f), dtype=np.float32) if baseline is None else np.array(
        np.broadcast_to(np.asarray(baseline, dtype=np.float32), (n, f))
    )
    target = np.array(np.broadcast_to(np.asarray(target, dtype=np.int64), (n,)))
    if steps < 1:
        raise ValueError("steps debe ser >= 1")
    out = np.zeros((n, f), dtype=np.float32)
    if n == 0:
        return out

    cap = batch_size
    if hasattr(model, "predict_batch"):
        cap = min(cap, max(1, model.predict_batch // GRAD_BATCH_FRACTION))
    cap = max(1, cap)
    steps_per_pass = min(steps, cap)
    rows_per_pass = max(1, cap // steps)
    alphas = (np.arange(steps, dtype=np.float32) + 0.5) / steps

    was_training = model.training
    flags = [p.requires_grad for p in model.parameters()]
    model.eval()
    for p in model.parameters():
        p.requires_grad_(False)
    try:
        for r0 in range(0, n, rows_per_pass):
            z = torch.from_numpy(Z[r0 : r0 + rows_per_pass])  # (r, f)
            b = torch.from_numpy(np.ascontiguousarray(base[r0 : r0 + rows_per_pass]))
            t = torch.from_numpy(target[r0 : r0 + rows_per_pass])
            r = len(z)
            grad_sum = torch.zeros(r, f)
            for s0 in range(0, steps, steps_per_pass):
                a = torch.from_numpy(alphas[s0 : s0 + steps_per_pass])  # (s,)
                s = len(a)
                # (r, s, f): b + alfa * (z - b); se aplana a (r*s, f) para la red.
                pts = b[:, None, :] + a[None, :, None] * (z - b)[:, None, :]
                pts = pts.reshape(r * s, f).requires_grad_(True)
                logits = model(pts)
                tt = t.repeat_interleave(s)
                chosen = logits.gather(1, tt[:, None]).sum()
                (g,) = torch.autograd.grad(chosen, pts)
                grad_sum += g.reshape(r, s, f).sum(dim=1)
            out[r0 : r0 + r] = ((z - b) * grad_sum / steps).numpy()
    finally:
        for p, flag in zip(model.parameters(), flags):
            p.requires_grad_(flag)
        model.train(was_training)
    return out


def model_inputs(artifact: Artifact, X_raw) -> np.ndarray:
    """Entrada exacta de la red para `X_raw` (la misma que usa `predict_proba`)."""
    return artifact.model_inputs(X_raw)


# --- Atribuciones por clase -----------------------------------------------------


def attributions_by_class(
    artifact: Artifact,
    X_raw,
    y,
    per_class: int = 1000,
    seed: int = 0,
    target: str = "true",
    steps: int = 64,
    baseline=None,
) -> pd.DataFrame:
    """Atribución media de cada feature, por clase real. Formato largo.

    Columnas: `clase` (clase real de los flujos), `feature`, `media_abs`
    (media del valor absoluto de la atribución: cuánto pesa la feature, sin
    importar el signo), `media` (media con signo: hacia dónde empuja) y `n`
    (flujos de esa clase usados). `y` son índices de `artifact.classes`.
    Se toman como mucho `per_class` flujos por clase, al azar con `seed`.
    `target="true"` atribuye hacia el logit de la clase real; `"pred"`, hacia el
    de la clase que predice la red.
    """
    if target not in ("true", "pred"):
        raise ValueError("target debe ser 'true' o 'pred'")
    X_raw = np.asarray(X_raw)
    y = np.asarray(y, dtype=np.int64)
    rng = np.random.default_rng(seed)
    rows = []
    for k in range(len(artifact.classes)):
        idx = np.flatnonzero(y == k)
        if len(idx) == 0:
            continue
        if len(idx) > per_class:
            idx = np.sort(rng.choice(idx, size=per_class, replace=False))
        Z = artifact.model_inputs(X_raw[idx])
        tgt = np.full(len(idx), k, dtype=np.int64)
        if target == "pred":
            tgt = _predict_logits(artifact.model, Z).argmax(dim=1).numpy()
        attr = integrated_gradients(artifact.model, Z, tgt, baseline=baseline, steps=steps)
        for j, name in enumerate(artifact.feature_columns):
            rows.append({
                "clase": artifact.classes[k],
                "feature": name,
                "media_abs": float(np.abs(attr[:, j]).mean()),
                "media": float(attr[:, j].mean()),
                "n": int(len(idx)),
            })
    return pd.DataFrame(rows, columns=["clase", "feature", "media_abs", "media", "n"])


# --- Nombres legibles -----------------------------------------------------------

_DIRS = {"bidirectional": "bidireccional", "src2dst": "origen→destino", "dst2src": "destino→origen"}
_STATS = {"min": "mínimo", "mean": "medio", "stddev": "desviación", "max": "máximo"}
_METRICS = {"duration_ms": "Duración {d} (ms)", "packets": "Paquetes {d}", "bytes": "Bytes {d}"}
_FIXED = {"protocol": "Protocolo", "ip_version": "Versión de IP", "dst_port": "Puerto de destino"}


def pretty_feature(name: str) -> str:
    """Nombre de feature legible, en español. Si no se reconoce, el mismo nombre."""
    if name in _FIXED:
        return _FIXED[name]
    m = re.fullmatch(r"(bidirectional|src2dst|dst2src)_(.+)", name)
    if not m:
        return name
    d, rest = _DIRS[m.group(1)], m.group(2)
    if rest in _METRICS:
        return _METRICS[rest].format(d=d)
    m2 = re.fullmatch(r"(min|mean|stddev|max)_ps", rest)
    if m2:
        return f"Tamaño de paquete {_STATS[m2.group(1)]} {d} (B)"
    m2 = re.fullmatch(r"(min|mean|stddev|max)_piat_ms", rest)
    if m2:
        return f"Tiempo entre paquetes {_STATS[m2.group(1)]} {d} (ms)"
    m2 = re.fullmatch(r"([a-z]+)_packets", rest)
    if m2:
        return f"Paquetes {m2.group(1).upper()} {d}"
    return name


# --- Gráficas -------------------------------------------------------------------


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


def _top(df: pd.DataFrame, clase: str, k: int) -> pd.DataFrame:
    return df[df["clase"] == clase].sort_values("media_abs", ascending=False).head(k)


def plot_top_features(df: pd.DataFrame, k: int = 12, path: str = "top_features.png", title: str | None = None) -> None:
    """Un panel por clase: barras horizontales de `media_abs` de las k features principales."""
    plt = _pyplot()
    classes = [c for c in CLASSES if c in set(df["clase"])] or sorted(set(df["clase"]))
    ncols = min(3, max(1, len(classes)))
    nrows = -(-len(classes) // ncols)
    fig, axes = plt.subplots(nrows, ncols, figsize=(6.2 * ncols, 0.42 * k * nrows + 1.8 * nrows), squeeze=False)
    for ax in axes.ravel()[len(classes):]:
        ax.set_visible(False)
    for ax, c in zip(axes.ravel(), classes):
        top = _top(df, c, k).iloc[::-1]
        ax.barh([pretty_feature(f) for f in top["feature"]], top["media_abs"],
                color=CLASS_COLORS.get(c, "#888888"))
        ax.set_title(c, color=CLASS_COLORS.get(c, TEXT), fontweight="bold", loc="left")
        ax.set_xlabel("Atribución media absoluta (logit)")
        ax.grid(axis="y", visible=False)
    fig.suptitle(title or f"Las {k} features con más peso en la decisión del modelo, por clase "
                 "(gradientes integrados)", color=TEXT, fontsize=13, x=0.01, ha="left")
    fig.tight_layout(rect=(0, 0, 1, 0.95))
    fig.savefig(path, dpi=150)
    plt.close(fig)


def plot_compare(
    df_a: pd.DataFrame, df_b: pd.DataFrame, label_a: str, label_b: str, clase: str, k: int = 12,
    path: str = "compara.png",
) -> None:
    """Para una clase: las k features principales de los dos modelos en el mismo eje.

    Modelo A con barra lisa y modelo B con relleno rayado, los dos en el color de la clase.
    """
    from matplotlib.patches import Patch

    plt = _pyplot()
    a = _top(df_a, clase, 10**9).set_index("feature")["media_abs"]
    b = _top(df_b, clase, 10**9).set_index("feature")["media_abs"]
    feats = a.add(b, fill_value=0).sort_values(ascending=False).head(k).index[::-1]
    color = CLASS_COLORS.get(clase, "#888888")
    y = np.arange(len(feats))
    h = 0.38
    fig, ax = plt.subplots(figsize=(8.5, 0.62 * len(feats) + 2.2))
    ax.barh(y + h / 2, [a.get(f, 0.0) for f in feats], h, color=color, edgecolor=color)
    ax.barh(y - h / 2, [b.get(f, 0.0) for f in feats], h, color="white", edgecolor=color, hatch="////")
    ax.set_yticks(y, [pretty_feature(f) for f in feats])
    ax.set_xlabel("Atribución media absoluta (logit)")
    ax.grid(axis="y", visible=False)
    ax.legend(
        handles=[Patch(facecolor=color, edgecolor=color, label=label_a),
                 Patch(facecolor="white", edgecolor=color, hatch="////", label=label_b)],
        loc="lower right", frameon=False,
    )
    ax.set_title(f"Clase {clase}: peso de cada feature en {label_a} y en {label_b}",
                 color=TEXT, loc="left", fontsize=12)
    fig.tight_layout()
    fig.savefig(path, dpi=150)
    plt.close(fig)


# --- Texto explicativo ----------------------------------------------------------

_METHOD_TEXT = """\
# Qué features usa cada modelo (gradientes integrados)

## Qué son los gradientes integrados

Una red neuronal es una "caja negra": da una puntuación por clase (el *logit*;
la probabilidad sale de convertir los logits con softmax) pero no dice por qué.
Los **gradientes integrados** (Sundararajan, Taly y Yan, "Axiomatic Attribution
for Deep Networks", ICML 2017) reparten esa puntuación entre las features de
entrada: a cada una le asignan un número, su *atribución*.

Cómo se calcula: se parte de un flujo de referencia y se va, en línea recta,
hasta el flujo real en muchos pasos pequeños (aquí 64). En cada paso se mide
el *gradiente*: cuánto cambiaría el logit de la clase si esa feature subiera un
poco. Se promedian los gradientes de todo el camino y se multiplican por cuánto
se movió cada feature. (El gradiente de un solo punto no basta: la red puede
estar "saturada" y dar gradiente casi cero aunque la feature importe.)

## El punto de partida

Es el flujo de referencia desde el que se camina. Aquí es el flujo "medio" del
entrenamiento: tras normalizar las features (restar la media y dividir por la
desviación del train) es el vector de ceros. Las atribuciones responden a
"¿qué hace este flujo, comparado con un flujo medio, para que la red le dé esta
puntuación?". Con otro punto de partida las atribuciones cambiarían.

## Positiva o negativa

- Atribución **positiva**: esa feature, con el valor que tiene el flujo, sube
  el logit de la clase respecto al flujo medio (empuja hacia esa clase).
- Atribución **negativa**: lo baja (empuja en contra).
- Las gráficas muestran la media del **valor absoluto**: cuánto pesa la
  feature, sin importar el signo. El CSV trae también la media con signo.

## Completitud

La suma de las atribuciones de todas las features es igual a
logit(flujo) - logit(punto de partida), salvo el error de aproximar la
integral con 64 pasos. Es una propiedad que se comprueba en los tests
(`tests/test_explain.py`): ninguna parte de la puntuación queda sin repartir.

## Advertencia

Las atribuciones dicen **en qué se apoya el modelo**, no qué causa el ataque ni
qué es lo que de verdad distingue al ataque del tráfico normal. Un modelo puede
apoyarse en un atajo del dataset (por ejemplo, que en CIC-IDS2017 las víctimas
responden en ~0 ms) y la atribución lo mostrará igual que una señal real.
Además, las features están correlacionadas entre sí: el peso se reparte entre
ellas de forma algo arbitraria.
"""


def _top5_section(label: str, df: pd.DataFrame) -> str:
    lines = [f"### {label}", ""]
    for c in [c for c in CLASSES if c in set(df["clase"])]:
        top = _top(df, c, 5)
        n = int(top["n"].iloc[0])
        items = ", ".join(f"{pretty_feature(r.feature)} ({r.media_abs:.2f})" for r in top.itertuples())
        lines.append(f"- **{c}** ({n} flujos): {items}")
    return "\n".join(lines) + "\n"


def write_explanation(path: Path, results: dict[str, pd.DataFrame], info: str) -> None:
    """`explicacion.md`: las 5 features principales por clase de cada modelo y el método."""
    parts = [_METHOD_TEXT, "## Resultados\n", info + "\n",
             "Entre paréntesis, la atribución media absoluta (en unidades de logit).\n"]
    parts += [_top5_section(label, df) for label, df in results.items()]
    path.write_text("\n".join(parts), encoding="utf-8")


# --- CLI ------------------------------------------------------------------------


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="python -m nids.explain", description="Gradientes integrados del NIDS")
    p.add_argument("--model", required=True, help="artefacto .pt a explicar")
    p.add_argument("--compare", default=None, help="segundo artefacto .pt, para comparar clase a clase")
    p.add_argument("--processed", default="data/processed", help="carpeta con <día>.parquet")
    p.add_argument("--days", nargs="+", default=["monday", "tuesday", "wednesday", "friday"])
    p.add_argument("--schedule", default="data/attack_schedule.yaml", help="calendario de ataques")
    p.add_argument("--split", choices=["val", "test"], default="val", help="partición a explicar")
    p.add_argument("--per-class", type=int, default=1000, help="flujos por clase")
    p.add_argument("--seed", type=int, default=0)
    p.add_argument("--steps", type=int, default=64, help="pasos de la integral")
    p.add_argument("--target", choices=["true", "pred"], default="true", help="clase real o predicha")
    p.add_argument("--top", type=int, default=12, help="features por gráfica")
    p.add_argument("--out", default="explicacion", help="carpeta de salida")
    return p


def main(argv: Sequence[str] | None = None) -> int:
    args = _parser().parse_args(argv)
    model_paths = [Path(args.model)] + ([Path(args.compare)] if args.compare else [])
    for mp in model_paths:
        if not mp.is_file():
            print(f"No existe el artefacto {mp}.", file=sys.stderr)
            return 1
    if args.compare and model_paths[0].stem == model_paths[1].stem:
        print("--model y --compare tienen el mismo nombre de archivo; renombra uno.", file=sys.stderr)
        return 1
    schedule_path = Path(args.schedule)
    if not schedule_path.is_file():
        print(f"No existe el calendario de ataques {schedule_path} (--schedule).", file=sys.stderr)
        return 1
    processed = Path(args.processed)
    missing = [d for d in args.days if not (processed / f"{d}.parquet").is_file()]
    if missing:
        print(f"Faltan los datos procesados de: {', '.join(missing)} en {processed}.", file=sys.stderr)
        return 1

    # Las mismas particiones que nids.train, con las mismas constantes.
    schedule = load_schedule(str(schedule_path))
    train_all, test = load_splits(str(processed), list(args.days), train_frac=TRAIN_FRAC, gap_s=GAP_S, schedule=schedule)
    _, val = split_train_val(train_all, train_frac=VAL_FRAC_OF_TRAIN, gap_s=GAP_S)
    del train_all
    part = val if args.split == "val" else test
    part = subsample_per_class(part, args.per_class, seed=args.seed)  # evita construir la matriz entera
    y = _label_indices(part["label"])

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    results: dict[str, pd.DataFrame] = {}
    for mp in model_paths:
        art = load_artifact(str(mp))
        X = to_feature_matrix(part, art.use_dst_port)
        df = attributions_by_class(art, X, y, per_class=args.per_class, seed=args.seed,
                                   target=args.target, steps=args.steps)
        df.to_csv(out / f"atribuciones_{mp.stem}.csv", index=False)
        plot_top_features(df, k=args.top, path=str(out / f"top_features_{mp.stem}.png"),
                          title=f"Las {args.top} features con más peso en la decisión de {mp.stem}, por clase "
                                "(gradientes integrados)")
        results[mp.stem] = df
        print(f"{mp.stem}: atribuciones escritas")
    if args.compare:
        a, b = (mp.stem for mp in model_paths)
        for c in [c for c in CLASSES if c in set(results[a]["clase"]) and c in set(results[b]["clase"])]:
            plot_compare(results[a], results[b], a, b, c, k=args.top, path=str(out / f"compara_{c}.png"))
    info = (f"Partición: {args.split}; como mucho {args.per_class} flujos por clase; semilla {args.seed}; "
            f"{args.steps} pasos; objetivo: clase {'real' if args.target == 'true' else 'predicha'}.")
    write_explanation(out / "explicacion.md", results, info)
    return 0


if __name__ == "__main__":
    sys.exit(main())
