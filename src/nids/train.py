"""Entrena y compara los modelos del NIDS (Random Forest y redes de PyTorch).

Separación de datos (nunca aleatoria):
- `load_splits` separa cada día por tiempo en train (70 %) y test (30 %),
  por herramienta de ataque (calendario `--schedule`), así cada herramienta
  aparece en train y en test.
- El train se vuelve a separar por tiempo (85 % / 15 %), también día a día,
  para sacar la validación, que es la que elige la época de parada y el mejor
  modelo. El test solo se usa para el informe final.

CLI:
    uv run python -m nids.train --processed data/processed \
        --days monday tuesday wednesday friday --out artifacts
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time
from collections.abc import Sequence
from pathlib import Path

import numpy as np
import pandas as pd
import torch

from nids.config import CLASSES, feature_columns
from nids.dataset import load_splits, temporal_split
from nids.evaluate import evaluate, format_report, recall_by_group
from nids.features import to_feature_matrix
from nids.labeling import load_schedule
from nids.models import (
    ARCHS,
    PS_CAP_BYTES,
    Artifact,
    augment_latency,
    cap_packet_sizes,
    save_artifact,
    train_model,
    train_random_forest,
)

TRAIN_FRAC = 0.7  # parte de cada día (y herramienta) que va a train+val; el resto, a test
VAL_FRAC_OF_TRAIN = 0.85
GAP_S = 120
ALL_MODELS = ["rf", *ARCHS]
# Los que se entrenan si no se pasa --models (ft_transformer solo si se pide).
DEFAULT_MODELS = ["rf", "residual_mlp", "cnn1d"]
# Tasa de aprendizaje y decaimiento de pesos por arquitectura, cuando no se
# pasan --lr / --weight-decay.
ARCH_DEFAULTS: dict[str, dict[str, float]] = {
    "residual_mlp": {"lr": 1e-3, "weight_decay": 1e-4},
    "cnn1d": {"lr": 1e-3, "weight_decay": 1e-4},
    "ft_transformer": {"lr": 1e-4, "weight_decay": 1e-5},
}
# Ablación = quitar una pieza cada vez y medir cuánto empeora el modelo.
ABLATIONS = ["ninguna", "sin_residual", "sin_batchnorm", "sin_dropout", "sin_pesos"]


def subsample_per_class(df: pd.DataFrame, max_rows: int | None, seed: int = 0) -> pd.DataFrame:
    """Como mucho `max_rows` filas por etiqueta, al azar con semilla fija.

    Solo para acelerar el entrenamiento; conserva el orden original.
    """
    if max_rows is None:
        return df
    parts = [
        g if len(g) <= max_rows else g.sample(n=max_rows, random_state=seed)
        for _, g in df.groupby("label", sort=True)
    ]
    if not parts:
        return df
    return pd.concat(parts).sort_index()


def split_train_val(df: pd.DataFrame, train_frac: float, gap_s: int) -> tuple[pd.DataFrame, pd.DataFrame]:
    """Separa el train en (train, validación) por tiempo, día a día.

    `temporal_split` corta cada etiqueta una sola vez. Si se aplicara sobre los
    días ya concatenados, la validación de `Benigno` saldría entera del último
    día. Por eso se corta cada día por separado (columna `day`) y se
    concatenan los dos lados. Sin columna `day` se hace un único corte. Si
    existe `split_group` (etiqueta + herramienta), se corta por ese grupo.
    """
    group_col = "split_group" if "split_group" in df.columns else "label"
    if "day" not in df.columns:
        return temporal_split(df, train_frac=train_frac, gap_s=gap_s, group_col=group_col)
    trains, vals = [], []
    for _, group in df.groupby("day", sort=False):
        tr, va = temporal_split(group, train_frac=train_frac, gap_s=gap_s, group_col=group_col)
        trains.append(tr)
        vals.append(va)
    if not trains:
        return df, df.iloc[0:0]
    return pd.concat(trains), pd.concat(vals)


def class_count_table(train: pd.DataFrame, val: pd.DataFrame, test: pd.DataFrame) -> str:
    """Tabla compacta de flujos por clase en train, validación y test."""
    parts = {"train": train, "val": val, "test": test}
    counts = {k: d["label"].value_counts() for k, d in parts.items()}
    width = max(len(c) for c in CLASSES)
    lines = [f"{'clase':<{width}} " + " ".join(f"{k:>9}" for k in parts)]
    for c in CLASSES:
        lines.append(f"{c:<{width}} " + " ".join(f"{int(counts[k].get(c, 0)):>9}" for k in parts))
    return "\n".join(lines)


def attack_count_table(train: pd.DataFrame, val: pd.DataFrame, test: pd.DataFrame) -> str:
    """Tabla de flujos por herramienta de ataque (columna `attack`, sin `""`)."""
    parts = {"train": train, "val": val, "test": test}
    counts = {k: d["attack"].value_counts() for k, d in parts.items()}
    attacks = sorted({a for c in counts.values() for a in c.index} - {""})
    width = max([len("herramienta"), *(len(a) for a in attacks)])
    lines = [f"{'herramienta':<{width}} " + " ".join(f"{k:>9}" for k in parts)]
    for a in attacks:
        lines.append(f"{a:<{width}} " + " ".join(f"{int(counts[k].get(a, 0)):>9}" for k in parts))
    return "\n".join(lines)


PARITY_TITLE = "Test sin super-paquetes (paridad con la captura en vivo)"
VAL_PARITY_TITLE = "Validación sin super-paquetes"


def git_commit() -> str | None:
    """Salida de `git rev-parse HEAD` en el directorio actual; `None` si falla."""
    try:
        r = subprocess.run(
            ["git", "rev-parse", "HEAD"], capture_output=True, text=True, timeout=5, check=True
        )
    except (OSError, subprocess.SubprocessError):
        return None
    return r.stdout.strip() or None


def _counts_by_class(y: np.ndarray) -> dict[str, int]:
    """Flujos por clase (índices de `CLASSES`) como dict clase -> n."""
    counts = np.bincount(y, minlength=len(CLASSES))
    return {c: int(counts[i]) for i, c in enumerate(CLASSES)}


def format_parity_section(
    results: dict[str, dict],
    key: str = "test_sin_superpaquetes",
    title: str = PARITY_TITLE,
    split: str = "test",
) -> str:
    """Tabla Markdown de `key` (macro-F1 y recall por clase) de cada modelo.

    Por defecto es `test_sin_superpaquetes`: el test restringido a flujos con
    `bidirectional_max_ps <= 1514` en el original, los únicos tamaños que puede
    ver la captura en vivo. Con `key="val_sin_superpaquetes"` es lo mismo en
    validación (`split` solo cambia la palabra de la frase introductoria).
    """
    subs = {name: res[key] for name, res in results.items()}
    if not subs:
        return ""
    lines = ["## " + title, ""]
    n = next(iter(subs.values()))["n"]
    lines.append(f"Flujos de {split} con `bidirectional_max_ps <= {PS_CAP_BYTES}` (antes del tope): {n}.")
    lines.append("")
    header = ["Modelo", "macro-F1"] + [f"recall {c}" for c in CLASSES]
    lines.append("| " + " | ".join(header) + " |")
    lines.append("| " + " | ".join(["---"] * len(header)) + " |")
    for name, sub in subs.items():
        cells = [name, f"{sub['macro_f1']:.3f}"] + [f"{sub['per_class'][c]['recall']:.3f}" for c in CLASSES]
        lines.append("| " + " | ".join(cells) + " |")
    return "\n".join(lines) + "\n"


def _label_indices(labels: pd.Series) -> np.ndarray:
    unknown = sorted(set(labels) - set(CLASSES))
    if unknown:
        raise ValueError(f"etiquetas desconocidas en el dataset: {unknown}")
    index = {c: i for i, c in enumerate(CLASSES)}
    return labels.map(index).to_numpy(dtype=np.int64)


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="python -m nids.train", description="Entrena y compara modelos del NIDS")
    p.add_argument("--processed", default="data/processed", help="carpeta con <día>.parquet")
    p.add_argument("--days", nargs="+", default=["monday", "tuesday", "wednesday", "friday"])
    p.add_argument("--out", default="artifacts", help="carpeta de salida")
    p.add_argument("--use-dst-port", action="store_true", help="experimento: añadir dst_port como feature")
    p.add_argument("--models", nargs="+", choices=ALL_MODELS, default=DEFAULT_MODELS)
    p.add_argument("--epochs", type=int, default=30)
    p.add_argument("--max-rows-per-class", type=int, default=None, help="submuestreo del train (no del test)")
    p.add_argument(
        "--seed",
        type=int,
        default=0,
        help="semilla: fija la inicialización de la red, el barajado, el aumento de latencia y el "
        "submuestreo. Para varias semillas, lanza varias ejecuciones con --seed y --out distintos",
    )
    p.add_argument("--device", choices=["auto", "cpu", "cuda"], default="auto",
                   help="dispositivo de las redes; auto = cuda si hay GPU, si no cpu")
    p.add_argument("--lr", type=float, default=None,
                   help="tasa de aprendizaje de las redes (por defecto, la de ARCH_DEFAULTS)")
    p.add_argument("--weight-decay", type=float, default=None,
                   help="decaimiento de pesos de AdamW (por defecto, el de ARCH_DEFAULTS)")
    p.add_argument(
        "--ablation",
        choices=ABLATIONS,
        default="ninguna",
        help="quitar una pieza: sin_residual, sin_batchnorm y sin_dropout (dropout 0) solo afectan a "
        "residual_mlp; sin_pesos (pérdida sin pesos por clase) afecta a todas las redes. "
        "El Random Forest no cambia",
    )
    p.add_argument(
        "--schedule",
        default="data/attack_schedule.yaml",
        help="calendario de ataques: separa train/test por herramienta",
    )
    p.add_argument(
        "--cap-packet-size",
        action="store_true",
        help=f"topar las features de tamaño de paquete a {PS_CAP_BYTES} bytes (paridad con la captura en vivo)",
    )
    p.add_argument(
        "--augment-latency",
        action="store_true",
        help="aumento de datos: simular un retardo de red aleatorio en el train (nunca val/test)",
    )
    return p


def main(argv: Sequence[str] | None = None) -> int:
    args = _parser().parse_args(argv)
    schedule_path = Path(args.schedule)
    if not schedule_path.is_file():
        print(
            f"No existe el calendario de ataques {schedule_path}. Hace falta para separar "
            f"train/test por herramienta. Usa --schedule RUTA (por defecto data/attack_schedule.yaml).",
            file=sys.stderr,
        )
        return 1
    processed = Path(args.processed)
    missing = [d for d in args.days if not (processed / f"{d}.parquet").is_file()]
    if missing:
        names = ", ".join(f"{processed / (d + '.parquet')}" for d in missing)
        print(
            f"Faltan los datos procesados de: {', '.join(missing)} ({names}). "
            f"Ejecuta antes: uv run python -m nids.dataset build --day <día>",
            file=sys.stderr,
        )
        return 1

    suffix = (
        ("_dstport" if args.use_dst_port else "")
        + ("_cap" if args.cap_packet_size else "")
        + ("_lat" if args.augment_latency else "")
        + ("" if args.ablation == "ninguna" else f"_abl-{args.ablation}")
    )
    device = ("cuda" if torch.cuda.is_available() else "cpu") if args.device == "auto" else args.device
    if device == "cuda" and not torch.cuda.is_available():
        print("--device cuda pedido, pero no hay GPU disponible", file=sys.stderr)
        return 1
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    schedule = load_schedule(str(schedule_path))
    train_all, test = load_splits(str(processed), list(args.days), train_frac=TRAIN_FRAC, gap_s=GAP_S, schedule=schedule)
    train, val = split_train_val(train_all, train_frac=VAL_FRAC_OF_TRAIN, gap_s=GAP_S)
    del train_all
    train = subsample_per_class(train, args.max_rows_per_class, seed=args.seed)
    print(f"flujos: train={len(train)} val={len(val)} test={len(test)}")
    print(class_count_table(train, val, test))
    print(attack_count_table(train, val, test))

    X_tr = to_feature_matrix(train, args.use_dst_port)
    X_va = to_feature_matrix(val, args.use_dst_port)
    X_te = to_feature_matrix(test, args.use_dst_port)
    y_tr, y_va, y_te = (_label_indices(d["label"]) for d in (train, val, test))
    test_attack = test["attack"].to_numpy(dtype=object)
    # Máscara con el test ORIGINAL (sin tope), antes de liberarlo.
    no_super = (test["bidirectional_max_ps"] <= PS_CAP_BYTES).to_numpy()
    no_super_va = (val["bidirectional_max_ps"] <= PS_CAP_BYTES).to_numpy()
    n_counts = {k: _counts_by_class(y) for k, y in (("n_train", y_tr), ("n_val", y_va), ("n_test", y_te))}
    commit = git_commit()
    del train, val, test  # ya están en X_* / y_*: se libera memoria
    names = np.array(CLASSES)
    cols = feature_columns(args.use_dst_port)
    if args.cap_packet_size:  # mismo tope para todos los modelos, RF incluido
        X_tr, X_va, X_te = (cap_packet_sizes(X, cols) for X in (X_tr, X_va, X_te))
    # El aumento va después del tope y solo sobre el train.
    augment = (lambda X, rng: augment_latency(X, cols, rng)) if args.augment_latency else None

    results: dict[str, dict] = {}
    val_f1: dict[str, float] = {}
    best_name, best_val, best_payload = None, -1.0, None

    for name in args.models:
        print(f"entrenando {name}...")
        extra: dict = {}
        run_cfg: dict = {"device": None, "lr": None, "weight_decay": None}
        t_fit = time.perf_counter()
        if name == "rf":
            # Una sola copia aumentada (sustituye al train: mismo tamaño).
            X_rf = augment(X_tr, np.random.default_rng(args.seed)) if augment is not None else X_tr
            rf = train_random_forest(X_rf, names[y_tr], random_state=args.seed)
            del X_rf
            pred_va = rf.predict(X_va) if len(X_va) else np.array([], dtype=str)
            val_f1[name] = evaluate(names[y_va], pred_va, CLASSES)["macro_f1"] if len(X_va) else 0.0
            n_params = None
            pred_te = rf.predict(X_te) if len(X_te) else np.array([], dtype=str)
            train_seconds = time.perf_counter() - t_fit
        else:
            torch.manual_seed(args.seed)
            arch_kwargs = {"dropout": 0.0} if name == "residual_mlp" and args.ablation == "sin_dropout" else {}
            if name == "residual_mlp" and args.ablation == "sin_residual":
                arch_kwargs["residual"] = False
            if name == "residual_mlp" and args.ablation == "sin_batchnorm":
                arch_kwargs["batchnorm"] = False
            model = ARCHS[name](X_tr.shape[1], len(CLASSES), **arch_kwargs)
            lr = args.lr if args.lr is not None else ARCH_DEFAULTS[name]["lr"]
            wd = args.weight_decay if args.weight_decay is not None else ARCH_DEFAULTS[name]["weight_decay"]
            run_cfg = {"device": device, "lr": lr, "weight_decay": wd}
            fit = train_model(
                model, X_tr, y_tr, X_va, y_va, epochs=args.epochs, lr=lr, seed=args.seed,
                augment=augment, device=device, weight_decay=wd,
                class_weighted=args.ablation != "sin_pesos",
            )
            val_f1[name] = fit["best_macro_f1"]
            extra = {"best_epoch": fit["best_epoch"], "history": fit["history"]}
            # X_* ya están topados si hace falta: cap_ps=False evita topar dos veces.
            train_seconds = time.perf_counter() - t_fit
            n_params = int(sum(p.numel() for p in model.parameters() if p.requires_grad))
            art = Artifact(model, fit["scaler_mean"], fit["scaler_std"], list(CLASSES), cols, args.use_dst_port, name)
            pred_va = names[art.predict_proba(X_va).argmax(axis=1)] if len(X_va) else np.array([], dtype=str)
            pred_te = names[art.predict_proba(X_te).argmax(axis=1)] if len(X_te) else np.array([], dtype=str)
            if val_f1[name] > best_val:
                best_name, best_val = name, val_f1[name]
                best_payload = (model, fit["scaler_mean"], fit["scaler_std"])

        res = evaluate(names[y_te], pred_te, CLASSES)
        res["recall_by_attack"] = recall_by_group(names[y_te], pred_te, test_attack)
        sub = evaluate(names[y_te][no_super], pred_te[no_super], CLASSES)
        res["test_sin_superpaquetes"] = {**sub, "n": int(no_super.sum())}
        val_res = evaluate(names[y_va], pred_va, CLASSES)
        val_sub = evaluate(names[y_va][no_super_va], pred_va[no_super_va], CLASSES)
        res["val_sin_superpaquetes"] = {**val_sub, "n": int(no_super_va.sum())}
        results[name] = res
        report = {
            "model": name,
            "use_dst_port": args.use_dst_port,
            "cap_packet_size": args.cap_packet_size,
            "augment_latency": args.augment_latency,
            "val_macro_f1": val_f1[name],
            "seed": args.seed,
            "ablation": args.ablation,
            **run_cfg,
            "epochs": args.epochs,
            "max_rows_per_class": args.max_rows_per_class,
            "days": list(args.days),
            "git_commit": commit,
            "train_seconds": train_seconds,
            "n_params": n_params,
            **n_counts,
            "val": val_res,
            **extra,
            **res,
        }
        (out / f"report_{name}{suffix}.json").write_text(json.dumps(report, indent=2, ensure_ascii=False))
        print(f"  {name}: val macro-F1={val_f1[name]:.3f} test macro-F1={res['macro_f1']:.3f}")

    text = format_report(results)
    if results:
        text += "\n" + format_parity_section(results)
        text += "\n" + format_parity_section(
            results, "val_sin_superpaquetes", VAL_PARITY_TITLE, "validación"
        )
    text += "\n"
    flags = f"use_dst_port={args.use_dst_port}, cap_packet_size={args.cap_packet_size}, augment_latency={args.augment_latency}"
    if best_name is not None:
        model, mean, std = best_payload
        best_path = out / f"best{suffix}.pt"
        save_artifact(
            str(best_path), model, mean, std, CLASSES, cols, best_name,
            use_dst_port=args.use_dst_port, cap_ps=args.cap_packet_size,
        )
        text += (
            f"Modelo seleccionado: **{best_name}** (macro-F1 de validación {best_val:.3f}; "
            f"la selección usa validación, nunca test). {flags}. "
            f"Guardado en `{best_path.name}`.\n"
        )
        print(f"mejor red: {best_name} -> {best_path}")
    else:
        text += f"Sin redes entrenadas: no se guarda artefacto. {flags}.\n"
    (out / f"report_comparison{suffix}.md").write_text(text)
    return 0


if __name__ == "__main__":
    sys.exit(main())
