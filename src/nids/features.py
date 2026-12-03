"""Extracción de flujos: el ÚNICO camino de *features* para entrenar y en vivo.

`extract_flows` (PCAP de entrenamiento) e `iter_flows` (interfaz en vivo o PCAP)
construyen el NFStreamer con la misma función `_streamer`, así la configuración
(timeouts, estadísticas) es idéntica en ambos casos.
"""

import ipaddress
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
    Para PCAP grandes (días de CIC-IDS2017) usar `iter_flow_frames`, que no
    carga todo en memoria.
    """
    frames = list(iter_flow_frames(source))
    if not frames:
        return pd.DataFrame()
    return pd.concat(frames, ignore_index=True)


def iter_flow_frames(source: str, chunk_size: int = 100_000) -> Iterator[pd.DataFrame]:
    """Flujos de `source` en DataFrames de como mucho `chunk_size` filas.

    Es la única conversión flujo -> fila (la usa también `extract_flows`).
    Sin flujos no produce ningún DataFrame.
    """
    if chunk_size < 1:
        raise ValueError("chunk_size debe ser >= 1")
    columns: list[str] | None = None
    rows: list[list] = []
    for flow in iter_flows(source):
        if columns is None:
            columns = flow.keys()
        rows.append(flow.values())
        if len(rows) >= chunk_size:
            yield pd.DataFrame(rows, columns=columns)
            rows = []
    if rows:
        yield pd.DataFrame(rows, columns=columns)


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


IGMP_PROTOCOL = 2
BROADCAST_IP = "255.255.255.255"


def _dst_in_scope(ip) -> bool:
    """Veredicto para una IP de destino. No parseable o vacía: en alcance."""
    if ip is None:
        return True
    text = str(ip).strip()
    if text == BROADCAST_IP:
        return False
    try:
        return not ipaddress.ip_address(text).is_multicast
    except ValueError:
        return True


def in_scope(df: pd.DataFrame) -> np.ndarray:
    """Máscara booleana de los flujos que el NIDS clasifica.

    Fuera de alcance (False): IGMP (`protocol == 2`), destino multicast
    (IPv4 224.0.0.0/4, IPv6 ff00::/8, p. ej. mDNS) y broadcast
    `255.255.255.255`. Ninguna clase de ataque usa ese tráfico local. Las IPs
    vacías o no parseables cuentan como en alcance (nunca se lanza excepción
    por ellas). Necesita las columnas `protocol` y `dst_ip` (`KeyError` si
    faltan). Se calcula una vez por IP de destino distinta. Es la única
    implementación: la usan `nids.dataset.load_splits` y `nids.live.run_live`.
    """
    missing = [c for c in ("protocol", "dst_ip") if c not in df.columns]
    if missing:
        raise KeyError(f"faltan columnas para el filtro de alcance: {missing}")
    if len(df) == 0:
        return np.zeros(0, dtype=bool)
    dst = df["dst_ip"]
    verdict = {ip: _dst_in_scope(ip) for ip in pd.unique(dst)}
    dst_ok = dst.map(verdict).to_numpy(dtype=bool)
    proto = pd.to_numeric(df["protocol"], errors="coerce").to_numpy()
    return dst_ok & (proto != IGMP_PROTOCOL)
