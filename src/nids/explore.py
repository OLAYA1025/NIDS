"""Análisis exploratorio (EDA) del dataset del NIDS.

Funciones que devuelven tablas para el notebook `notebooks/explorar_dataset.ipynb`.
No dibujan nada: las gráficas van en el notebook. Reutilizan el filtro de
alcance, el etiquetado por herramienta, la separación temporal y el
preprocesado del entrenamiento, para que lo que se ve aquí sea lo que ve el
modelo.

Privacidad: las grabaciones del laboratorio llevan IPs y horas reales. Estas
funciones las usan solo para etiquetar; las tablas que devuelven son
agregados (recuentos, proporciones, cuantiles) o puntos sin identificadores.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

import numpy as np
import pandas as pd

from nids.config import CLASSES, feature_columns
from nids.dataset import CIC_TZ, temporal_split
from nids.features import extract_flows, in_scope, to_feature_matrix
from nids.labeling import AttackWindow, attack_names
from nids.models import PS_CAP_BYTES, cap_packet_sizes, fit_scaler, preprocess
from nids.train import GAP_S, TRAIN_FRAC, VAL_FRAC_OF_TRAIN, split_train_val

TIME_COL = "bidirectional_first_seen_ms"
# Partes de la separación temporal. "hueco": flujos descartados entre partes.
SPLIT_ORDER = ["train", "val", "test", "hueco"]
_ORDERS = {"label": CLASSES, "split": SPLIT_ORDER}


# --- Carga y separación ---------------------------------------------------------


def load_days(
    processed_dir: str,
    days: list[str],
    schedule: list[AttackWindow] | None = None,
    scope_filter: bool = True,
) -> pd.DataFrame:
    """Lee `<processed_dir>/<día>.parquet` de cada día y los une.

    Igual que `nids.dataset.load_splits`, pero sin separar: quita los flujos
    fuera de alcance (si `scope_filter`) y añade `day` y `attack` (herramienta
    según `schedule`, `""` en el benigno o sin calendario). Índice 0..n-1.
    """
    frames = []
    for day in days:
        df = pd.read_parquet(Path(processed_dir) / f"{day}.parquet")
        if scope_filter:
            df = df[in_scope(df)]
        if schedule is not None:
            attack = attack_names(df, schedule, CIC_TZ).to_numpy(dtype=object)
        else:
            attack = np.full(len(df), "", dtype=object)
        frames.append(df.assign(day=day, attack=attack))
    return pd.concat(frames, ignore_index=True)


def assign_splits(
    df: pd.DataFrame,
    train_frac: float = TRAIN_FRAC,
    val_frac_of_train: float = VAL_FRAC_OF_TRAIN,
    gap_s: int = GAP_S,
) -> pd.Series:
    """Parte de cada flujo en el entrenamiento: train, val, test o hueco.

    Reproduce `nids.train.main`: por día, `temporal_split` por herramienta
    (`label|attack`) y después `split_train_val` sobre la parte de train.
    Los flujos que ninguna parte se queda (el hueco de `gap_s` antes de cada
    corte) salen como "hueco". `df` necesita `bidirectional_first_seen_ms`,
    `label` y, si existen, `day` y `attack`. El índice debe ser único.
    """
    if not df.index.is_unique:
        raise ValueError("assign_splits necesita un índice sin repetidos")
    attack = df["attack"].astype(str) if "attack" in df.columns else ""
    work = pd.DataFrame(
        {
            TIME_COL: df[TIME_COL].to_numpy(dtype=np.int64),
            "label": df["label"].to_numpy(),
            "split_group": (df["label"].astype(str) + "|" + attack).to_numpy(),
            "day": df["day"].to_numpy() if "day" in df.columns else "todo",
        },
        index=df.index,
    )
    split = pd.Series("hueco", index=df.index, dtype=object, name="split")
    for _, group in work.groupby("day", sort=False):
        train, test = temporal_split(group, train_frac=train_frac, gap_s=gap_s, group_col="split_group")
        train, val = split_train_val(train, train_frac=val_frac_of_train, gap_s=gap_s)
        split.loc[test.index] = "test"
        split.loc[train.index] = "train"
        split.loc[val.index] = "val"
    return split


# --- Recuentos y proporciones -----------------------------------------------------


def _ordered(values, order: list[str] | None) -> list:
    present = list(values)
    if order is None:
        return present
    return [v for v in order if v in present] + [v for v in present if v not in order]


def count_table(df: pd.DataFrame, index: str, columns: str) -> pd.DataFrame:
    """Recuento de flujos `index` × `columns` con una columna `total`.

    Las clases (`label`) y las partes (`split`) salen en su orden canónico; si
    `columns` es una de ellas, aparecen todas, aunque tengan 0 flujos.
    """
    table = pd.crosstab(df[index], df[columns])
    order = _ORDERS.get(columns)
    if order is not None:
        cols = order + [c for c in table.columns if c not in order]
        table = table.reindex(columns=cols, fill_value=0)
    table = table.reindex(index=_ordered(table.index, _ORDERS.get(index)))
    table.columns.name = None
    table["total"] = table.sum(axis=1)
    return table


def share_by_class(mask, labels) -> pd.Series:
    """Fracción de flujos con `mask` cierto en cada clase (NaN si no hay flujos)."""
    s = pd.Series(np.asarray(mask, dtype=bool)).groupby(np.asarray(labels)).mean()
    return s.reindex(CLASSES)


def superpacket_share(df: pd.DataFrame) -> pd.Series:
    """Fracción de flujos de cada clase con algún paquete de más de 1514 bytes."""
    return share_by_class(df["bidirectional_max_ps"] > PS_CAP_BYTES, df["label"]).rename("superpaquetes")


def zero_duration_share(df: pd.DataFrame) -> pd.Series:
    """Fracción de flujos de cada clase que duran 0 ms."""
    return share_by_class(df["bidirectional_duration_ms"] == 0, df["label"]).rename("duracion_0")


# --- Duplicados, fugas y etiquetas en conflicto ------------------------------------


def _row_hash(df: pd.DataFrame) -> np.ndarray:
    """Huella de cada fila con las features del modelo (sin puerto de destino)."""
    X = to_feature_matrix(df)
    return pd.util.hash_pandas_object(pd.DataFrame(X), index=False).to_numpy()


def _per_class(frame: pd.DataFrame) -> pd.DataFrame:
    return frame.reindex([c for c in CLASSES if c in frame.index] + [c for c in frame.index if c not in CLASSES])


def duplicate_summary(df: pd.DataFrame) -> pd.DataFrame:
    """Por clase: flujos, vectores de features distintos y fracción repetida."""
    d = pd.DataFrame({"label": df["label"].to_numpy(), "h": _row_hash(df)})
    out = d.groupby("label").agg(flujos=("h", "size"), distintos=("h", "nunique"))
    out["fraccion_duplicada"] = 1.0 - out["distintos"] / out["flujos"]
    return _per_class(out)


def split_leakage(df: pd.DataFrame, split, seen: str = "train", target: str = "test") -> pd.DataFrame:
    """Por clase: flujos de `target` cuyo vector exacto ya está en `seen`.

    Si muchos flujos de test son copias de flujos de train, el test mide en
    parte memoria y no generalización.
    """
    h = _row_hash(df)
    s = np.asarray(split, dtype=object)
    in_target = s == target
    hit = np.isin(h[in_target], h[s == seen])
    d = pd.DataFrame({"label": df["label"].to_numpy()[in_target], "hit": hit})
    out = d.groupby("label").agg(flujos=("hit", "size"), vistos_en_train=("hit", "sum"))
    out["fraccion"] = out["vistos_en_train"] / out["flujos"]
    return _per_class(out)


def label_conflicts(df: pd.DataFrame) -> pd.DataFrame:
    """Por clase: flujos cuyo vector exacto aparece también con otra etiqueta.

    Esos flujos no se pueden acertar todos: es error irreducible (ruido de
    etiquetas o features que no distinguen las clases).
    """
    d = pd.DataFrame({"h": _row_hash(df), "label": df["label"].to_numpy()})
    n_labels = d.groupby("h")["label"].nunique()
    d["conflicto"] = d["h"].map(n_labels).to_numpy() > 1
    out = d.groupby("label").agg(flujos=("conflicto", "size"), en_conflicto=("conflicto", "sum"))
    out["fraccion"] = out["en_conflicto"] / out["flujos"]
    return _per_class(out)


# --- Features: variabilidad, correlación y PCA --------------------------------------


def feature_variability(df: pd.DataFrame, cols: list[str] | None = None) -> pd.DataFrame:
    """Por feature: nº de valores distintos, valor más común y su fracción.

    Ordenado de más a menos dominado por un solo valor: arriba quedan las
    features constantes o casi constantes, que aportan poco al modelo.
    """
    cols = list(cols) if cols is not None else feature_columns()
    n = len(df)
    rows = []
    for c in cols:
        counts = df[c].value_counts(dropna=False)
        rows.append({
            "feature": c,
            "n_distintos": int(len(counts)),
            "valor_mas_comun": counts.index[0] if len(counts) else np.nan,
            "fraccion_mas_comun": float(counts.iloc[0] / n) if n else np.nan,
        })
    out = pd.DataFrame(rows)
    return out.sort_values("fraccion_mas_comun", ascending=False, kind="stable").reset_index(drop=True)


def _matrix(df: pd.DataFrame, cols: list[str]) -> np.ndarray:
    X = df[cols].to_numpy(dtype=np.float64)
    return np.nan_to_num(X, nan=0.0, posinf=0.0, neginf=0.0)


def correlation_matrix(
    df: pd.DataFrame, cols: list[str] | None = None, max_rows: int = 200_000, seed: int = 0
) -> pd.DataFrame:
    """Correlación de Pearson entre features, en la escala que ve el modelo.

    Se calcula tras `preprocess` (logaritmo con signo y z-score) sobre como
    mucho `max_rows` filas al azar. Las features constantes se quitan: su
    correlación no está definida.
    """
    cols = list(cols) if cols is not None else feature_columns()
    sample = df if len(df) <= max_rows else df.sample(n=max_rows, random_state=seed)
    X = _matrix(sample, cols)
    Z = preprocess(X, *fit_scaler(X)).astype(np.float64)
    keep = Z.std(axis=0) > 0
    kept = [c for c, k in zip(cols, keep) if k]
    corr = np.corrcoef(Z[:, keep], rowvar=False)
    return pd.DataFrame(np.atleast_2d(corr), index=kept, columns=kept)


def correlated_pairs(corr: pd.DataFrame, threshold: float = 0.95) -> pd.DataFrame:
    """Parejas de features con |correlación| >= `threshold`, de mayor a menor."""
    names = list(corr.columns)
    values = corr.to_numpy()
    rows = [
        (names[i], names[j], float(values[i, j]))
        for i in range(len(names))
        for j in range(i + 1, len(names))
        if abs(values[i, j]) >= threshold
    ]
    out = pd.DataFrame(rows, columns=["a", "b", "corr"])
    order = out["corr"].abs().sort_values(ascending=False, kind="stable").index
    return out.loc[order].reset_index(drop=True)


@dataclass
class Pca2D:
    """Proyección en 2 dimensiones (PCA) con el preprocesado del modelo."""

    cols: list[str]
    mean: np.ndarray
    std: np.ndarray
    center: np.ndarray
    components: np.ndarray  # (2, n_features)
    explained: np.ndarray  # fracción de varianza de cada eje
    cap_ps: bool

    def _z(self, df: pd.DataFrame) -> np.ndarray:
        X = _matrix(df, self.cols)
        if self.cap_ps:
            X = cap_packet_sizes(X, self.cols)
        return preprocess(X, self.mean, self.std).astype(np.float64)

    def transform(self, df: pd.DataFrame) -> np.ndarray:
        """Coordenadas (n, 2) de cada flujo de `df` en el plano ajustado."""
        return (self._z(df) - self.center) @ self.components.T


def fit_pca_2d(df: pd.DataFrame, cols: list[str] | None = None, cap_ps: bool = True) -> Pca2D:
    """Ajusta el plano de las 2 direcciones de mayor varianza.

    Antes se aplica lo mismo que en el modelo recomendado: tope de tamaño de
    paquete (si `cap_ps`), logaritmo con signo y z-score. Conviene ajustarlo
    con una muestra equilibrada por clase (`train.subsample_per_class`).
    """
    cols = list(cols) if cols is not None else feature_columns()
    X = _matrix(df, cols)
    if cap_ps:
        X = cap_packet_sizes(X, cols)
    mean, std = fit_scaler(X)
    Z = preprocess(X, mean, std).astype(np.float64)
    center = Z.mean(axis=0)
    _, s, vt = np.linalg.svd(Z - center, full_matrices=False)
    var = s**2
    explained = var[:2] / var.sum() if var.sum() > 0 else np.zeros(2)
    components = vt[:2]
    if components.shape[0] < 2:  # menos de 2 features o filas: segundo eje nulo
        components = np.vstack([components, np.zeros((2 - components.shape[0], len(cols)))])
        explained = np.pad(explained, (0, 2 - len(explained)))
    return Pca2D(cols, mean, std, center, components, np.asarray(explained, dtype=np.float64), cap_ps)


def quantiles(df: pd.DataFrame, features, by="label", q=(0.1, 0.5, 0.9)) -> pd.DataFrame:
    """Cuantiles de cada feature por grupo, en formato largo.

    Columnas: los de `by`, `feature` y una por cuantil (`p10`, `p50`, `p90`…).
    """
    by = [by] if isinstance(by, str) else list(by)
    features = list(features)
    t = df.groupby(by)[features].quantile(list(q)).reset_index()
    qcol = t.columns[len(by)]
    long = t.melt(id_vars=[*by, qcol], var_name="feature", value_name="valor")
    out = long.pivot_table(index=[*by, "feature"], columns=qcol, values="valor", sort=False)
    out.columns = [f"p{round(float(x) * 100)}" for x in out.columns]
    return out.reset_index()


# --- Grabaciones del laboratorio -----------------------------------------------------

# Atacante del laboratorio: el namespace `atk` (scripts/attacker-ns.sh).
LAB_ATTACKER_IP = "192.168.50.200"
# (protocolo, puerto mínimo, puerto máximo, clase) del servicio atacado, en
# orden: gana la primera regla. Son los ataques de la guía de validación.
LAB_RULES: tuple[tuple[int, int, int, str], ...] = (
    (6, 2222, 2222, "FuerzaBruta"),  # hydra -s 2222 (SSH)
    (6, 8080, 8080, "DoS"),  # slowhttptest contra :8080 (también hping3 -p 8080)
    (6, 1, 1000, "PortScan"),  # nmap -sS -p 1-1000
)
UNKNOWN = "Desconocido"


def label_lab_flows(
    df: pd.DataFrame,
    attacker_ip: str = LAB_ATTACKER_IP,
    rules: tuple[tuple[int, int, int, str], ...] = LAB_RULES,
) -> pd.Series:
    """Etiqueta aproximada de los flujos de una grabación del laboratorio.

    Flujo sin el atacante: `Benigno`. Con el atacante: la clase de la primera
    regla que encaja con el protocolo y el puerto del servicio (el del otro
    extremo); si ninguna encaja (p. ej. su DNS), `Desconocido`. Es una
    heurística para explorar, no un etiquetado oficial: para entrenar hacen
    falta los horarios de cada ataque.
    """
    src = df["src_ip"].astype(str).to_numpy()
    dst = df["dst_ip"].astype(str).to_numpy()
    from_attacker = src == attacker_ip
    involved = from_attacker | (dst == attacker_ip)
    port = np.where(from_attacker, df["dst_port"], df["src_port"]).astype(np.int64)
    proto = pd.to_numeric(df["protocol"], errors="coerce").fillna(-1).to_numpy(dtype=np.int64)
    out = np.where(involved, UNKNOWN, "Benigno").astype(object)
    pending = involved.copy()
    for p, lo, hi, label in rules:
        hit = pending & (proto == p) & (port >= lo) & (port <= hi)
        out[hit] = label
        pending &= ~hit
    return pd.Series(out, index=df.index, name="label")


def load_pcap_flows(path: str) -> pd.DataFrame:
    """Flujos en alcance de un PCAP, con el mismo extractor que en vivo."""
    df = extract_flows(str(path))
    if len(df) == 0:
        return df
    return df[in_scope(df)].reset_index(drop=True)
