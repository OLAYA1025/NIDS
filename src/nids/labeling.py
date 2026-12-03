"""Etiquetado de flujos de CIC-IDS2017 a partir de la tabla de ataques.

Un flujo recibe la etiqueta de una ventana de ataque si:
  - su par de IPs {src_ip, dst_ip} es {atacante, víctima} en cualquier
    dirección, y
  - su instante de inicio (`bidirectional_first_seen_ms`, epoch en ms, UTC)
    cae en [start, end], ambos extremos incluidos. Las horas del YAML tienen
    resolución de segundo, así que `end` cubre su segundo entero: un flujo que
    empieza en `end + 999 ms` todavía es de la ventana y uno en `end + 1 s` ya
    no. Sin esto quedarían huecos de menos de 1 s entre ventanas contiguas
    (p. ej. 12:59:59 → 13:00:00).
Si encajan varias ventanas, gana la primera en el orden de la lista (el orden
del YAML). Si no encaja ninguna, el flujo es `Benigno`.

`attack_names` devuelve, con la misma regla de emparejamiento, el nombre de la
ventana (la herramienta, p. ej. `FTP-Patator`) o `""` si no encaja ninguna. Se
usa para separar train/test por herramienta.

Las ventanas con etiqueta `EXCLUDE_LABEL` marcan ataques fuera del alcance de
la Fase 1 (Heartbleed, Botnet): sus flujos no son benignos y la construcción
del dataset los descarta.
"""

from __future__ import annotations

from dataclasses import dataclass
from datetime import datetime
from zoneinfo import ZoneInfo

import numpy as np
import pandas as pd
import yaml

from nids.config import CLASSES

EXCLUDE_LABEL = "Excluir"
BENIGN_LABEL = CLASSES[0]
# Milisegundos que se suman a `end` para cubrir el segundo entero.
END_OF_SECOND_MS = 999
VALID_LABELS = frozenset(CLASSES) | {EXCLUDE_LABEL}


@dataclass(frozen=True)
class AttackWindow:
    label: str
    attacker_ip: str
    victim_ip: str
    start: datetime
    end: datetime
    name: str = ""


def _as_list(value) -> list[str]:
    if isinstance(value, (list, tuple)):
        return [str(v) for v in value]
    return [str(value)]


def load_schedule(path: str) -> list[AttackWindow]:
    """Lee la tabla de ataques y devuelve una ventana por par (atacante, víctima).

    La zona horaria sale de la clave de primer nivel `timezone` del YAML (las
    horas del archivo son hora local del laboratorio); `start`/`end` se
    devuelven como datetimes con zona. Una etiqueta desconocida lanza
    ValueError.
    """
    with open(path, encoding="utf-8") as fh:
        data = yaml.safe_load(fh)
    if not isinstance(data, dict) or "timezone" not in data or "attacks" not in data:
        raise ValueError(f"{path}: se esperan las claves 'timezone' y 'attacks'")
    zone = ZoneInfo(str(data["timezone"]))

    windows: list[AttackWindow] = []
    for i, entry in enumerate(data["attacks"]):
        label = entry.get("label")
        if label not in VALID_LABELS:
            raise ValueError(f"{path}: entrada {i} ({entry.get('name')!r}) con etiqueta desconocida {label!r}")
        date = str(entry["date"])
        start = datetime.fromisoformat(f"{date} {entry['start']}").replace(tzinfo=zone)
        end = datetime.fromisoformat(f"{date} {entry['end']}").replace(tzinfo=zone)
        if end < start:
            raise ValueError(f"{path}: entrada {i} ({entry.get('name')!r}) termina antes de empezar")
        for attacker in _as_list(entry["attacker_ip"]):
            for victim in _as_list(entry["victim_ip"]):
                windows.append(AttackWindow(label, attacker, victim, start, end, str(entry["name"])))
    return windows


def _epoch_ms(dt: datetime, zone: ZoneInfo) -> int:
    if dt.tzinfo is None:
        dt = dt.replace(tzinfo=zone)
    return int(dt.timestamp() * 1000)


def _match_windows(df: pd.DataFrame, schedule: list[AttackWindow], tz: str) -> np.ndarray:
    """Índice en `schedule` de la ventana que encaja con cada flujo, o -1.

    Única implementación de la regla de emparejamiento (par de IPs en
    cualquier dirección, [start, end + END_OF_SECOND_MS], gana la primera).
    `tz` solo se usa para ventanas con datetimes sin zona. Vectorizado: un
    recorrido por ventana, ninguno por flujo.
    """
    zone = ZoneInfo(tz)
    src = df["src_ip"].astype(str).to_numpy()
    dst = df["dst_ip"].astype(str).to_numpy()
    t = df["bidirectional_first_seen_ms"].to_numpy(dtype=np.int64)

    match = np.full(len(df), -1, dtype=np.int64)
    for i, w in enumerate(schedule):
        lo = _epoch_ms(w.start, zone)
        hi = _epoch_ms(w.end, zone) + END_OF_SECOND_MS  # fin de ventana = final de su segundo
        pair = ((src == w.attacker_ip) & (dst == w.victim_ip)) | ((src == w.victim_ip) & (dst == w.attacker_ip))
        hit = (match < 0) & pair & (t >= lo) & (t <= hi)
        match[hit] = i
    return match


def _lookup(match: np.ndarray, values: list[str], default: str) -> np.ndarray:
    table = np.array([*values, default], dtype=object)  # -1 apunta al último: `default`
    return table[match]


def label_flows(df: pd.DataFrame, schedule: list[AttackWindow], tz: str) -> pd.Series:
    """Devuelve la etiqueta de cada flujo (mismo índice que `df`).

    Valores en `CLASSES` ∪ {EXCLUDE_LABEL}. `tz` solo se usa para interpretar
    ventanas con datetimes sin zona (naive); las ventanas con zona (las de
    `load_schedule`) se comparan tal cual. Los timestamps de los flujos son
    epoch UTC y no dependen de `tz`.
    """
    match = _match_windows(df, schedule, tz)
    labels = _lookup(match, [w.label for w in schedule], BENIGN_LABEL)
    return pd.Series(labels, index=df.index, name="label", dtype=object)


def attack_names(df: pd.DataFrame, schedule: list[AttackWindow], tz: str) -> pd.Series:
    """Nombre de la ventana de ataque de cada flujo, o `""` (mismo índice que `df`).

    Misma regla de emparejamiento que `label_flows`. Varias ventanas pueden
    compartir nombre (una por par de IPs).
    """
    match = _match_windows(df, schedule, tz)
    names = _lookup(match, [w.name for w in schedule], "")
    return pd.Series(names, index=df.index, name="attack", dtype=object)
