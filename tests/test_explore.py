"""Análisis exploratorio del dataset (nids.explore) y su notebook."""

import json
from pathlib import Path

import numpy as np
import pandas as pd
import pytest

from nids import explore
from nids.config import CLASSES, feature_columns
from nids.dataset import load_splits
from nids.train import GAP_S, TRAIN_FRAC, VAL_FRAC_OF_TRAIN, split_train_val

FEATURES = feature_columns()
DAY_MS = 86_400_000


def _day(seed: int, n: int = 120, labels=("Benigno", "PortScan", "DoS"), start_ms: int = 0) -> pd.DataFrame:
    """Día sintético con el esquema de los parquet de `nids.dataset`."""
    rng = np.random.default_rng(seed)
    cols = feature_columns(use_dst_port=True)
    parts = []
    for k, label in enumerate(labels):
        df = pd.DataFrame(np.abs(rng.normal(k * 5.0 + 1.0, 1.0, (n, len(cols)))), columns=cols)
        df["protocol"] = 6.0
        df["bidirectional_first_seen_ms"] = start_ms + np.sort(rng.integers(0, 3_600_000, size=n))
        df["bidirectional_last_seen_ms"] = df["bidirectional_first_seen_ms"] + 10
        df["label"] = label
        df["src_ip"] = "192.168.10.3"
        df["dst_ip"] = "192.168.10.50"
        df["src_port"] = 40000
        parts.append(df)
    return pd.concat(parts, ignore_index=True)


@pytest.fixture
def processed(tmp_path):
    folder = tmp_path / "processed"
    folder.mkdir()
    monday = _day(0)
    monday.loc[0, "dst_ip"] = "224.0.0.251"  # multicast (mDNS): fuera de alcance
    monday.to_parquet(folder / "monday.parquet", index=False)
    _day(1, start_ms=4 * DAY_MS).to_parquet(folder / "friday.parquet", index=False)
    return folder


def _features(rows) -> pd.DataFrame:
    """Filas con todas las features a 0 salvo las indicadas en cada dict."""
    df = pd.DataFrame(0.0, index=range(len(rows)), columns=FEATURES)
    for i, row in enumerate(rows):
        for k, v in row.items():
            df.loc[i, k] = v
    return df


# --- Carga y separación ---------------------------------------------------------


def test_load_days_adds_day_attack_and_filters_scope(processed):
    df = explore.load_days(str(processed), ["monday", "friday"])
    assert list(df.index) == list(range(len(df)))
    assert set(df["day"]) == {"monday", "friday"}
    assert (df["attack"] == "").all()
    assert "224.0.0.251" not in set(df["dst_ip"])
    assert len(df) == 2 * 360 - 1


def test_assign_splits_matches_training_split(processed):
    df = explore.load_days(str(processed), ["monday", "friday"])
    split = explore.assign_splits(df)

    train_all, test = load_splits(str(processed), ["monday", "friday"], train_frac=TRAIN_FRAC, gap_s=GAP_S)
    train, val = split_train_val(train_all, train_frac=VAL_FRAC_OF_TRAIN, gap_s=GAP_S)

    counts = split.value_counts()
    assert counts["train"] == len(train)
    assert counts["val"] == len(val)
    assert counts["test"] == len(test)
    assert counts.get("hueco", 0) == len(df) - len(train) - len(val) - len(test)
    # Mismas clases en cada parte que en el entrenamiento real.
    for part, ref in (("train", train), ("val", val), ("test", test)):
        got = df.loc[split == part, "label"].value_counts().sort_index()
        assert got.to_dict() == ref["label"].value_counts().sort_index().to_dict()


def test_assign_splits_cuts_each_attack_tool_separately():
    # Dos herramientas de la misma clase en franjas distintas: cada una debe
    # aparecer en train y en test (como en `load_splits` con calendario).
    t = np.arange(200, dtype=np.int64) * 1_000
    df = pd.DataFrame({
        "bidirectional_first_seen_ms": np.concatenate([t, 10_000_000 + t]),
        "label": "FuerzaBruta",
        "attack": ["FTP-Patator"] * 200 + ["SSH-Patator"] * 200,
        "day": "tuesday",
    })
    split = explore.assign_splits(df, gap_s=1)
    for tool in ("FTP-Patator", "SSH-Patator"):
        parts = set(split[df["attack"] == tool])
        assert {"train", "val", "test"} <= parts


def test_assign_splits_requires_unique_index():
    df = pd.DataFrame(
        {"bidirectional_first_seen_ms": [1, 2], "label": ["Benigno", "Benigno"]}, index=[0, 0]
    )
    with pytest.raises(ValueError):
        explore.assign_splits(df)


# --- Recuentos y proporciones -----------------------------------------------------


def test_count_table_orders_classes_and_fills_zero():
    df = pd.DataFrame({"day": ["monday", "monday", "friday"], "label": ["Benigno", "DoS", "Benigno"]})
    table = explore.count_table(df, "day", "label")
    assert list(table.columns) == [*CLASSES, "total"]
    assert table.loc["monday", "PortScan"] == 0
    assert table.loc["monday", "total"] == 2
    assert table.loc["friday", "Benigno"] == 1


def test_count_table_orders_splits():
    df = pd.DataFrame({"label": ["DoS", "DoS", "Benigno"], "split": ["test", "train", "hueco"]})
    table = explore.count_table(df, "label", "split")
    assert list(table.columns) == [*explore.SPLIT_ORDER, "total"]
    assert list(table.index) == ["Benigno", "DoS"]


def test_superpacket_and_zero_duration_share():
    df = _features([
        {"bidirectional_max_ps": 9000, "bidirectional_duration_ms": 5},
        {"bidirectional_max_ps": 100, "bidirectional_duration_ms": 0},
        {"bidirectional_max_ps": 100, "bidirectional_duration_ms": 0},
        {"bidirectional_max_ps": 1514, "bidirectional_duration_ms": 3},
        {"bidirectional_max_ps": 1515, "bidirectional_duration_ms": 0},
        {"bidirectional_max_ps": 60000, "bidirectional_duration_ms": 0},
    ])
    df["label"] = ["Benigno"] * 4 + ["DoS"] * 2
    sp = explore.superpacket_share(df)
    zd = explore.zero_duration_share(df)
    assert list(sp.index) == CLASSES
    assert sp["Benigno"] == pytest.approx(0.25)  # 1514 no es super-paquete
    assert sp["DoS"] == pytest.approx(1.0)
    assert np.isnan(sp["PortScan"])  # clase ausente
    assert zd["Benigno"] == pytest.approx(0.5)
    assert zd["DoS"] == pytest.approx(1.0)


# --- Duplicados, fugas y etiquetas en conflicto ------------------------------------


def _dup_frame() -> pd.DataFrame:
    df = _features([
        {"bidirectional_packets": 2},  # A
        {"bidirectional_packets": 2},  # A (copia)
        {"bidirectional_packets": 3},  # B
        {"bidirectional_packets": 2},  # A, pero etiquetado como PortScan
        {"bidirectional_packets": 9},  # C
    ])
    df["label"] = ["Benigno", "Benigno", "Benigno", "PortScan", "PortScan"]
    return df


def test_duplicate_summary_counts_repeated_feature_vectors():
    summary = explore.duplicate_summary(_dup_frame())
    assert summary.loc["Benigno", "flujos"] == 3
    assert summary.loc["Benigno", "distintos"] == 2
    assert summary.loc["Benigno", "fraccion_duplicada"] == pytest.approx(1 / 3)
    assert summary.loc["PortScan", "fraccion_duplicada"] == pytest.approx(0.0)


def test_split_leakage_counts_test_rows_seen_in_train():
    df = _dup_frame()
    split = pd.Series(["train", "hueco", "train", "test", "test"])
    leak = explore.split_leakage(df, split)
    assert leak.loc["PortScan", "flujos"] == 2
    assert leak.loc["PortScan", "vistos_en_train"] == 1  # el vector A está en train
    assert leak.loc["PortScan", "fraccion"] == pytest.approx(0.5)


def test_label_conflicts_finds_same_vector_with_two_labels():
    conflicts = explore.label_conflicts(_dup_frame())
    assert conflicts.loc["Benigno", "en_conflicto"] == 2
    assert conflicts.loc["PortScan", "en_conflicto"] == 1
    assert conflicts.loc["PortScan", "fraccion"] == pytest.approx(0.5)


# --- Features: variabilidad, correlación y PCA --------------------------------------


def test_feature_variability_puts_constant_columns_first():
    rng = np.random.default_rng(0)
    df = pd.DataFrame({"a": rng.normal(size=50), "b": 7.0, "c": [0.0] * 45 + [1.0] * 5})
    var = explore.feature_variability(df, ["a", "b", "c"])
    assert list(var["feature"][:2]) == ["b", "c"]
    first = var.iloc[0]
    assert first["n_distintos"] == 1 and first["valor_mas_comun"] == 7.0
    assert first["fraccion_mas_comun"] == pytest.approx(1.0)
    assert var.iloc[1]["fraccion_mas_comun"] == pytest.approx(0.9)


def test_correlation_matrix_and_pairs():
    rng = np.random.default_rng(0)
    a = np.abs(rng.normal(10, 3, 500))
    df = pd.DataFrame({"a": a, "b": a * 2.0, "c": np.abs(rng.normal(10, 3, 500)), "k": 1.0})
    corr = explore.correlation_matrix(df, ["a", "b", "c", "k"])
    assert "k" not in corr.columns  # constante: sin correlación definida
    pairs = explore.correlated_pairs(corr, threshold=0.95)
    assert list(pairs.columns) == ["a", "b", "corr"]
    assert [tuple(r) for r in pairs[["a", "b"]].to_numpy()] == [("a", "b")]
    # En escala logarítmica, log1p(2a) no es exactamente lineal en log1p(a).
    assert pairs["corr"].iloc[0] > 0.99


def test_pca_2d_separates_classes_and_projects_new_data():
    rng = np.random.default_rng(0)
    low = pd.DataFrame(np.abs(rng.normal(1, 0.1, (100, len(FEATURES)))), columns=FEATURES)
    high = pd.DataFrame(np.abs(rng.normal(1000, 50, (100, len(FEATURES)))), columns=FEATURES)
    df = pd.concat([low, high], ignore_index=True)
    pca = explore.fit_pca_2d(df)
    xy = pca.transform(df)
    assert xy.shape == (200, 2)
    assert pca.explained.shape == (2,)
    assert pca.explained[0] >= pca.explained[1] and pca.explained.sum() <= 1.0 + 1e-6
    # Las dos nubes quedan a lados opuestos del primer eje.
    assert np.sign(xy[:100, 0].mean()) != np.sign(xy[100:, 0].mean())
    assert pca.transform(low.iloc[:3]).shape == (3, 2)


def test_pca_2d_caps_packet_sizes_like_the_model():
    df = _features([
        {"bidirectional_max_ps": v, "bidirectional_packets": p}
        for v, p in ((100, 1), (1514, 5), (9000, 5), (60000, 5))
    ])
    capped = explore.fit_pca_2d(df)
    assert capped.cap_ps is True
    xy = capped.transform(df)
    # 9000 y 60000 se topan a 1514: las tres últimas filas caen en el mismo punto.
    assert np.allclose(xy[1], xy[2]) and np.allclose(xy[2], xy[3])
    raw = explore.fit_pca_2d(df, cap_ps=False)
    assert raw.cap_ps is False
    xy_raw = raw.transform(df)
    assert not np.allclose(xy_raw[2], xy_raw[3])


def test_quantiles_long_format():
    df = pd.DataFrame({
        "label": ["Benigno"] * 3 + ["DoS"] * 3,
        "x": [1.0, 2.0, 3.0, 10.0, 20.0, 30.0],
    })
    q = explore.quantiles(df, ["x"], by="label", q=(0.5,))
    assert list(q.columns) == ["label", "feature", "p50"]
    assert q.set_index("label").loc["DoS", "p50"] == 20.0


# --- Grabaciones del laboratorio -----------------------------------------------------


def test_label_lab_flows_by_attacker_and_server_port():
    atk = explore.LAB_ATTACKER_IP
    df = pd.DataFrame({
        "src_ip": [atk, atk, atk, atk, "192.168.50.1", "192.168.50.56"],
        "dst_ip": ["192.168.50.1", "192.168.50.1", "192.168.50.1", "192.168.50.1", atk, "142.250.78.36"],
        "src_port": [40000, 40001, 40002, 40003, 2222, 50000],
        "dst_port": [2222, 8080, 80, 53, 40004, 443],
        "protocol": [6, 6, 6, 17, 6, 6],
    })
    labels = explore.label_lab_flows(df)
    assert list(labels) == ["FuerzaBruta", "DoS", "PortScan", explore.UNKNOWN, "FuerzaBruta", "Benigno"]
    assert list(labels.index) == list(df.index)


def test_load_pcap_flows_uses_the_live_extractor(tiny_pcap):
    df = explore.load_pcap_flows(tiny_pcap)
    assert len(df) == 22  # ver conftest.build_tiny_packets
    assert set(FEATURES) <= set(df.columns)
    assert list(df.index) == list(range(len(df)))


# --- Notebook -----------------------------------------------------------------------

NOTEBOOKS = Path(__file__).resolve().parent.parent / "notebooks"


def test_notebooks_are_saved_without_outputs():
    # Los resultados pueden llevar datos de la red del laboratorio, y el
    # repositorio es público: el notebook se guarda siempre vacío.
    notebooks = sorted(NOTEBOOKS.glob("*.ipynb"))
    assert notebooks, "falta notebooks/explorar_dataset.ipynb"
    for nb in notebooks:
        for cell in json.loads(nb.read_text(encoding="utf-8"))["cells"]:
            if cell["cell_type"] == "code":
                assert cell.get("outputs") == [], f"{nb.name}: guárdalo sin resultados"
                assert cell.get("execution_count") is None, f"{nb.name}: guárdalo sin ejecutar"


def test_notebook_code_is_valid_python():
    for nb in sorted(NOTEBOOKS.glob("*.ipynb")):
        for i, cell in enumerate(json.loads(nb.read_text(encoding="utf-8"))["cells"]):
            if cell["cell_type"] == "code":
                compile("".join(cell["source"]), f"{nb.name}[{i}]", "exec")
