"""Evaluación común a todos los modelos (Random Forest y redes de PyTorch).

Métrica principal: macro-F1 (media sin ponderar del F1 de cada clase), junto
con el recall por clase. La accuracy se incluye solo como dato secundario,
porque con mucho tráfico benigno puede ser alta aunque se pierdan ataques.
"""

from collections.abc import Sequence

import numpy as np
from sklearn.metrics import (
    accuracy_score,
    confusion_matrix,
    f1_score,
    precision_recall_fscore_support,
)

from nids.config import CLASSES


def evaluate(y_true, y_pred, classes: list[str]) -> dict:
    """Métricas de clasificación con `y_true` / `y_pred` como nombres de clase.

    - `per_class[c]`: precision, recall, f1 y support (nº de muestras reales
      de `c`), en el orden de `classes`.
    - `confusion`: filas = clase real, columnas = clase predicha, en el orden
      de `classes`.
    - `macro_f1`: media del F1 solo sobre las clases con support > 0 en
      `y_true`. Una clase ausente del test no tiene recall definido; si se
      contara como 0 bajaría el macro-F1 sin que el modelo haya fallado nada.
      Si el modelo predice por error una clase ausente, el fallo sigue
      contando: baja el recall (y el F1) de la clase real.
    - `accuracy`: fracción de aciertos (secundaria).
    """
    y_true = np.asarray(y_true)
    y_pred = np.asarray(y_pred)
    labels = list(classes)

    precision, recall, f1, support = precision_recall_fscore_support(
        y_true, y_pred, labels=labels, zero_division=0
    )
    per_class = {
        c: {
            "precision": float(precision[i]),
            "recall": float(recall[i]),
            "f1": float(f1[i]),
            "support": int(support[i]),
        }
        for i, c in enumerate(labels)
    }

    present = [c for c in labels if per_class[c]["support"] > 0]
    macro_f1 = (
        float(f1_score(y_true, y_pred, labels=present, average="macro", zero_division=0))
        if present
        else 0.0
    )

    cm = confusion_matrix(y_true, y_pred, labels=labels)
    return {
        "macro_f1": macro_f1,
        "accuracy": float(accuracy_score(y_true, y_pred)) if len(y_true) else 0.0,
        "per_class": per_class,
        "confusion": [[int(v) for v in row] for row in cm],
    }


def _row(cells: Sequence[str]) -> str:
    return "| " + " | ".join(cells) + " |"


def format_report(results: dict[str, dict]) -> str:
    """Informe Markdown comparando modelos (salida de `evaluate` por modelo).

    Una tabla resumen (macro-F1, accuracy y recall por clase) y, por cada
    modelo, su matriz de confusión. Las clases siguen el orden de
    `per_class` de cada resultado (normalmente `CLASSES`).
    """
    first = next(iter(results.values()), None)
    classes = list(first["per_class"]) if first else list(CLASSES)

    lines = ["## Comparación de modelos", ""]
    header = ["Modelo", "macro-F1", "accuracy"] + [f"recall {c}" for c in classes]
    lines.append(_row(header))
    lines.append(_row(["---"] * len(header)))
    for name, res in results.items():
        cells = [name, f"{res['macro_f1']:.3f}", f"{res['accuracy']:.3f}"]
        cells += [f"{res['per_class'][c]['recall']:.3f}" for c in classes]
        lines.append(_row(cells))

    for name, res in results.items():
        lines += ["", f"### Matriz de confusión: {name}", ""]
        lines.append("Filas = clase real, columnas = clase predicha.")
        lines.append("")
        lines.append(_row(["real \\ predicho"] + classes))
        lines.append(_row(["---"] * (len(classes) + 1)))
        for c, row in zip(classes, res["confusion"]):
            lines.append(_row([c] + [str(v) for v in row]))

    return "\n".join(lines) + "\n"
