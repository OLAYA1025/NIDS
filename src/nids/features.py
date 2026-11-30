"""Extracción de flujos: el ÚNICO camino de *features* para entrenar y en vivo.

`extract_flows` (PCAP de entrenamiento) e `iter_flows` (interfaz en vivo o PCAP)
construyen el NFStreamer con la misma función `_streamer`, así la configuración
(timeouts, estadísticas) es idéntica en ambos casos.
"""

from collections.abc import Iterator

import numpy as np
import pandas as pd
from nfstream import NFStreamer
from nfstream.flow import NFlow  # no se reexporta en el paquete raíz

from nids.config import ACTIVE_TIMEOUT_S, IDLE_TIMEOUT_S, feature_columns


def _streamer(source: str) -> NFStreamer:
    """NFStreamer con la configuración común. `source`: ruta a PCAP o interfaz."""
    return NFStreamer(
        source=source,
        statistical_analysis=True,  # en nfstream 6.x no existe `statistics`
        n_dissections=0,  # sin DPI: no usamos campos de aplicación
        idle_timeout=IDLE_TIMEOUT_S,
        active_timeout=ACTIVE_TIMEOUT_S,
    )


def extract_flows(source: str) -> pd.DataFrame:
    """Todos los flujos de un PCAP como DataFrame (una fila por flujo).

    Se construye a partir de `iter_flows` (mismos valores que en vivo). No se usa
    `NFStreamer.to_pandas` porque escribe un CSV temporal en el directorio actual
    y reconvierte los tipos al releerlo. Un PCAP sin flujos devuelve un
    DataFrame vacío (sin columnas: nfstream solo las expone a través de un flujo).
    """
    columns: list[str] | None = None
    rows: list[list] = []
    for flow in iter_flows(source):
        if columns is None:
            columns = flow.keys()
        rows.append(flow.values())
    if columns is None:
        return pd.DataFrame()
    return pd.DataFrame(rows, columns=columns)


def iter_flows(source: str) -> Iterator[NFlow]:
    """Itera los flujos según expiran (uso en vivo; `source` puede ser interfaz)."""
    yield from _streamer(source)


def to_feature_matrix(df: pd.DataFrame, use_dst_port: bool = False) -> np.ndarray:
    """Matriz float32 con las columnas de `feature_columns(use_dst_port)` en orden.

    NaN e infinitos se sustituyen por 0. Si falta alguna columna se lanza
    `KeyError` con sus nombres (no se rellena en silencio).
    """
    cols = feature_columns(use_dst_port)
    missing = [c for c in cols if c not in df.columns]
    if missing:
        raise KeyError(f"faltan columnas de features: {missing}")
    X = df[cols].to_numpy(dtype=np.float64)
    X = np.nan_to_num(X, nan=0.0, posinf=0.0, neginf=0.0)
    return X.astype(np.float32)
