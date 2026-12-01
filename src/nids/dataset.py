"""Construcción del dataset de CIC-IDS2017 y separación temporal train/test.

`build_day` convierte el PCAP de un día en un parquet de flujos etiquetados,
leyendo el PCAP por bloques (un día pesa 8-13 GB). `temporal_split` separa
train y test por tiempo, nunca al azar. `load_splits` aplica la separación a
cada día y concatena.

CLI:
    uv run python -m nids.dataset build --day tuesday
    uv run python -m nids.dataset stats --day tuesday
"""

from __future__ import annotations

import argparse
import os
import sys
from collections.abc import Sequence
from datetime import datetime, timezone
from pathlib import Path
from zoneinfo import ZoneInfo

import numpy as np
import pandas as pd
import pyarrow as pa
import pyarrow.parquet as pq

from nids.config import CLASSES, feature_columns
from nids.features import in_scope, iter_flow_frames
from nids.labeling import EXCLUDE_LABEL, AttackWindow, attack_names, label_flows, load_schedule

# Zona horaria del laboratorio de CIC-IDS2017 (Fredericton, NB; ADT en julio).
CIC_TZ = "America/Moncton"

# Columnas guardadas además de las features (con dst_port) y `label`. No son
# entradas del modelo: sirven para auditar el etiquetado y para la separación
# temporal.
EXTRA_COLUMNS: list[str] = [
    "src_ip",
    "dst_ip",
    "src_port",
    "bidirectional_first_seen_ms",
    "bidirectional_last_seen_ms",
]

# Nombres de los PCAP por día. Sin confirmar en el servidor de descarga: el CLI
# acepta `--pcap RUTA` para usar otro nombre.
DAY_PCAPS: dict[str, str] = {
    "monday": "Monday-WorkingHours.pcap",
    "tuesday": "Tuesday-WorkingHours.pcap",
    "wednesday": "Wednesday-WorkingHours.pcap",
    "friday": "Friday-WorkingHours.pcap",
}

_TIME_COL = "bidirectional_first_seen_ms"


def _schema() -> pa.Schema:
    """Esquema fijo del parquet, igual en todos los bloques y en un día vacío.

    Las features van como float64 (el modelo las usa como float de todos modos);
    puertos y marcas de tiempo como int64; IPs y etiqueta como texto.
    """
    fields = []
    for col in feature_columns(use_dst_port=True):
        fields.append(pa.field(col, pa.int64() if col == "dst_port" else pa.float64()))
    fields += [
        pa.field("src_ip", pa.string()),
        pa.field("dst_ip", pa.string()),
        pa.field("src_port", pa.int64()),
        pa.field("bidirectional_first_seen_ms", pa.int64()),
        pa.field("bidirectional_last_seen_ms", pa.int64()),
        pa.field("label", pa.string()),
    ]
    return pa.schema(fields)


def _to_table(df: pd.DataFrame, schema: pa.Schema) -> pa.Table:
    arrays = []
    for field in schema:
        col = df[field.name]
        if pa.types.is_string(field.type):
            col = col.astype(str)
        elif pa.types.is_integer(field.type):
            col = col.astype(np.int64)
        else:
            col = col.astype(np.float64)
        arrays.append(pa.array(col.to_numpy(), type=field.type))
    return pa.Table.from_arrays(arrays, schema=schema)


def build_day(
    pcap_path: str,
    schedule: list[AttackWindow],
    out_parquet: str,
    tz: str = CIC_TZ,
    chunk_size: int = 100_000,
) -> None:
    """Extrae, etiqueta y guarda los flujos de un PCAP en `out_parquet`.

    Se procesa por bloques de `chunk_size` flujos: cada bloque se etiqueta, se
    quitan los flujos `Excluir` (ataques fuera de alcance) y se añade al parquet
    (un row group por bloque). Columnas: `feature_columns(use_dst_port=True)` +
    `EXTRA_COLUMNS` + `label`. Un PCAP sin flujos produce un parquet vacío con
    el mismo esquema. Se escribe a un archivo temporal y se renombra al final,
    así un fallo a medias no deja un parquet incompleto con el nombre bueno.
    """
    schema = _schema()
    out = Path(out_parquet)
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp = out.with_name(out.name + ".tmp")
    try:
        with pq.ParquetWriter(str(tmp), schema) as writer:
            wrote = False
            for chunk in iter_flow_frames(pcap_path, chunk_size=chunk_size):
                chunk = chunk.assign(label=label_flows(chunk, schedule, tz))
                chunk = chunk[chunk["label"] != EXCLUDE_LABEL]
                if len(chunk):
                    writer.write_table(_to_table(chunk, schema))
                    wrote = True
            if not wrote:
                writer.write_table(schema.empty_table())
        os.replace(tmp, out)
    finally:
        if tmp.exists():
            tmp.unlink()


def temporal_split(
    df: pd.DataFrame, train_frac: float = 0.7, gap_s: int = 120, group_col: str = "label"
) -> tuple[pd.DataFrame, pd.DataFrame]:
    """Separa `df` en (train, test) por tiempo de inicio, dentro de cada grupo.

    El grupo es el valor de `group_col` (por defecto la etiqueta; con
    `split_group` es etiqueta + herramienta de ataque). Para cada grupo se
    ordenan sus flujos por `bidirectional_first_seen_ms`
    y el corte es el instante de inicio del flujo en la posición
    `train_frac * n`. Train: flujos que empiezan antes de `corte - gap_s`.
    Test: flujos que empiezan en el corte o después. Los del hueco
    `[corte - gap_s, corte)` se descartan, para que flujos casi simultáneos
    (la misma sesión partida por los timeouts) no queden a ambos lados.

    El corte es por grupo (`group_col`, por defecto la etiqueta), no uno
    por día: en CIC cada ataque ocupa una franja horaria, y un corte único
    dejaría clases enteras solo en train o solo en test. Por la misma razón conviene cortar por herramienta: dos
    herramientas de la misma clase (FTP-Patator y SSH-Patator) ocupan franjas
    distintas. Los grupos con menos de 2 flujos van enteros a train.
    Nunca es aleatorio. Se conservan las columnas y el orden original.
    """
    if not 0.0 < train_frac < 1.0:
        raise ValueError("train_frac debe estar en (0, 1)")
    t = df[_TIME_COL].to_numpy(dtype=np.int64)
    labels = df[group_col].to_numpy()
    gap_ms = int(gap_s * 1000)
    train_mask = np.zeros(len(df), dtype=bool)
    test_mask = np.zeros(len(df), dtype=bool)
    for label in pd.unique(labels):
        in_group = labels == label
        n = int(in_group.sum())
        if n < 2:
            train_mask |= in_group
            continue
        times = np.sort(t[in_group])
        cut_idx = min(max(int(n * train_frac), 1), n - 1)
        cut = times[cut_idx]
        train_mask |= in_group & (t < cut - gap_ms)
        test_mask |= in_group & (t >= cut)
    return df[train_mask], df[test_mask]


def load_splits(
    processed_dir: str,
    days: list[str],
    train_frac: float = 0.7,
    gap_s: int = 120,
    schedule: list[AttackWindow] | None = None,
    scope_filter: bool = True,
) -> tuple[pd.DataFrame, pd.DataFrame]:
    """Lee `<processed_dir>/<día>.parquet`, separa cada día y concatena.

    Añade la columna `day`. Sin `schedule`, la separación es por día y, dentro,
    por etiqueta. Con `schedule`, se recalcula la herramienta de cada flujo
    (`attack`, `""` en el benigno; los parquet no la guardan) con la hora del
    laboratorio (`CIC_TZ`), se añade `split_group = label + "|" + attack` y se
    separa por `split_group`, así cada herramienta aparece en train y en test.
    Con `scope_filter` (por defecto), antes de todo se quitan los flujos fuera
    de alcance (`nids.features.in_scope`: IGMP, multicast, broadcast), el mismo
    filtro que aplica `nids.live.run_live`.
    """
    trains, tests = [], []
    group_col = "label" if schedule is None else "split_group"
    for day in days:
        df = pd.read_parquet(Path(processed_dir) / f"{day}.parquet")
        if scope_filter:
            df = df[in_scope(df)]
        if schedule is not None:
            attack = attack_names(df, schedule, CIC_TZ)
            df = df.assign(attack=attack, split_group=df["label"].astype(str) + "|" + attack)
        train, test = temporal_split(df, train_frac=train_frac, gap_s=gap_s, group_col=group_col)
        trains.append(train.assign(day=day))
        tests.append(test.assign(day=day))
    return pd.concat(trains, ignore_index=True), pd.concat(tests, ignore_index=True)


# --- CLI --------------------------------------------------------------------


def _fmt_ms(ms: int, zone: timezone | ZoneInfo, name: str) -> str:
    return datetime.fromtimestamp(ms / 1000, tz=zone).strftime("%Y-%m-%d %H:%M:%S") + f" {name}"


def _print_stats(parquet_path: Path) -> None:
    df = pd.read_parquet(parquet_path, columns=["label", "bidirectional_first_seen_ms", "bidirectional_last_seen_ms"])
    print(f"{parquet_path}: {len(df)} flujos")
    counts = df["label"].value_counts()
    for label in CLASSES:
        print(f"  {label:<12} {int(counts.get(label, 0))}")
    if len(df) == 0:
        print("  (sin flujos: no hay horas que mostrar)")
        return
    first = int(df["bidirectional_first_seen_ms"].min())
    last = int(df["bidirectional_last_seen_ms"].max())
    local = ZoneInfo(CIC_TZ)
    print(f"  primer flujo: {_fmt_ms(first, timezone.utc, 'UTC')} | {_fmt_ms(first, local, CIC_TZ)}")
    print(f"  último flujo: {_fmt_ms(last, timezone.utc, 'UTC')} | {_fmt_ms(last, local, CIC_TZ)}")


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="python -m nids.dataset", description="Dataset CIC-IDS2017 para el NIDS")
    sub = p.add_subparsers(dest="cmd", required=True)

    b = sub.add_parser("build", help="PCAP de un día -> parquet etiquetado")
    b.add_argument("--day", required=True, choices=sorted(DAY_PCAPS))
    b.add_argument("--raw", default="data/raw", help="carpeta con los PCAP")
    b.add_argument("--out", default="data/processed", help="carpeta de salida")
    b.add_argument("--schedule", default="data/attack_schedule.yaml")
    b.add_argument("--pcap", help="ruta del PCAP si el nombre no es el esperado")

    s = sub.add_parser("stats", help="recuento por clase de un parquet ya construido")
    s.add_argument("--day", required=True, choices=sorted(DAY_PCAPS))
    s.add_argument("--out", default="data/processed")
    return p


def main(argv: Sequence[str] | None = None) -> int:
    args = _parser().parse_args(argv)
    out = Path(args.out) / f"{args.day}.parquet"
    if args.cmd == "build":
        pcap = Path(args.pcap) if args.pcap else Path(args.raw) / DAY_PCAPS[args.day]
        if not pcap.is_file():
            print(f"No existe el PCAP {pcap}. Revisa la descarga o usa --pcap RUTA.", file=sys.stderr)
            return 1
        schedule = load_schedule(args.schedule)
        build_day(str(pcap), schedule, str(out), CIC_TZ)
    elif not out.is_file():
        print(f"No existe {out}. Ejecuta antes: build --day {args.day}", file=sys.stderr)
        return 1
    _print_stats(out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
