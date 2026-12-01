import warnings

import pytest

from nids.config import CLASSES
from nids.evaluate import evaluate, format_report


def _evaluate_strict(y_true, y_pred, classes):
    """Llama a evaluate convirtiendo cualquier aviso en error."""
    with warnings.catch_warnings():
        warnings.simplefilter("error")
        return evaluate(y_true, y_pred, classes)


def test_evaluate_perfect_prediction_gives_macro_f1_one():
    y = ["Benigno", "PortScan", "DoS", "DDoS", "FuerzaBruta", "Benigno"]
    res = _evaluate_strict(y, list(y), CLASSES)
    assert res["macro_f1"] == pytest.approx(1.0)
    assert res["accuracy"] == pytest.approx(1.0)
    assert list(res["per_class"]) == CLASSES
    for c in CLASSES:
        assert set(res["per_class"][c]) == {"precision", "recall", "f1", "support"}
        assert res["per_class"][c]["recall"] == pytest.approx(1.0)
        assert isinstance(res["per_class"][c]["support"], int)
    assert res["per_class"]["Benigno"]["support"] == 2
    # Matriz de confusión diagonal, filas = real, columnas = predicho.
    assert res["confusion"] == [
        [2, 0, 0, 0, 0],
        [0, 1, 0, 0, 0],
        [0, 0, 1, 0, 0],
        [0, 0, 0, 1, 0],
        [0, 0, 0, 0, 1],
    ]
    assert all(isinstance(v, int) for row in res["confusion"] for v in row)


def test_evaluate_reports_zero_recall_for_missed_class():
    y_true = ["Benigno", "Benigno", "PortScan", "PortScan", "DoS"]
    y_pred = ["Benigno", "Benigno", "Benigno", "Benigno", "DoS"]
    res = _evaluate_strict(y_true, y_pred, CLASSES)
    assert res["per_class"]["PortScan"]["recall"] == 0.0
    assert res["per_class"]["PortScan"]["support"] == 2
    assert res["per_class"]["DoS"]["recall"] == pytest.approx(1.0)
    assert res["macro_f1"] < 1.0
    # Filas = real (PortScan es la fila 1), columnas = predicho (Benigno, col 0).
    assert res["confusion"][1][0] == 2
    assert res["accuracy"] == pytest.approx(3 / 5)


def test_evaluate_handles_class_absent_in_test():
    # DDoS y FuerzaBruta no aparecen en el test: no deben lanzar excepción,
    # ni avisos, ni arrastrar el macro-F1 a la baja con ceros.
    y = ["Benigno", "PortScan", "DoS", "Benigno"]
    res = _evaluate_strict(y, list(y), CLASSES)
    assert res["macro_f1"] == pytest.approx(1.0)
    assert res["per_class"]["DDoS"]["support"] == 0
    assert res["per_class"]["FuerzaBruta"]["support"] == 0
    assert len(res["confusion"]) == len(CLASSES)
    assert all(len(row) == len(CLASSES) for row in res["confusion"])


def test_evaluate_absent_class_predicted_counts_as_error_not_in_macro():
    # Una clase sin soporte que el modelo predice por error no entra en el
    # macro-F1, pero el error sí baja el F1 de la clase real.
    y_true = ["Benigno", "Benigno", "DoS", "DoS"]
    y_pred = ["Benigno", "DDoS", "DoS", "DoS"]
    res = _evaluate_strict(y_true, y_pred, CLASSES)
    f1_ben = res["per_class"]["Benigno"]["f1"]
    f1_dos = res["per_class"]["DoS"]["f1"]
    assert res["macro_f1"] == pytest.approx((f1_ben + f1_dos) / 2)


def test_format_report_contains_models_and_classes():
    y = ["Benigno", "PortScan", "DoS", "DDoS", "FuerzaBruta"]
    perfect = evaluate(y, list(y), CLASSES)
    worse = evaluate(y, ["Benigno"] * 5, CLASSES)
    text = format_report({"random_forest": perfect, "mlp": worse})
    assert "random_forest" in text
    assert "mlp" in text
    assert "macro" in text.lower()
    for c in CLASSES:
        assert c in text
    assert "1.000" in text  # tres decimales


def test_recall_by_group():
    from nids.evaluate import recall_by_group

    y_true = ["FuerzaBruta", "FuerzaBruta", "FuerzaBruta", "FuerzaBruta", "Benigno", "DoS"]
    y_pred = ["FuerzaBruta", "Benigno", "FuerzaBruta", "FuerzaBruta", "Benigno", "Benigno"]
    groups = ["FTP-Patator", "FTP-Patator", "SSH-Patator", "SSH-Patator", "", "Hulk"]
    res = recall_by_group(y_true, y_pred, groups)
    assert list(res) == ["FTP-Patator", "Hulk", "SSH-Patator"]  # sin el grupo vacío, ordenado
    assert res["FTP-Patator"] == {"recall": pytest.approx(0.5), "support": 2}
    assert res["SSH-Patator"] == {"recall": pytest.approx(1.0), "support": 2}
    assert res["Hulk"] == {"recall": 0.0, "support": 1}
    assert isinstance(res["Hulk"]["support"], int) and isinstance(res["Hulk"]["recall"], float)
    assert recall_by_group([], [], []) == {}


def test_format_report_includes_recall_by_attack_table():
    y = ["Benigno", "FuerzaBruta"]
    res = evaluate(y, list(y), CLASSES)
    res["recall_by_attack"] = {"SSH-Patator": {"recall": 0.25, "support": 4}}
    text = format_report({"rf": res, "mlp": dict(res, recall_by_attack={"SSH-Patator": {"recall": 1.0, "support": 4}})})
    assert "Recall por herramienta de ataque" in text
    row = next(ln for ln in text.splitlines() if ln.startswith("| SSH-Patator"))
    assert "0.250" in row and "1.000" in row and "4" in row
    # Sin la clave, no hay tabla.
    assert "Recall por herramienta" not in format_report({"rf": evaluate(y, list(y), CLASSES)})
