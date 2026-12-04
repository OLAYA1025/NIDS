"""Registro de tráfico: una línea de `traffic.flows.jsonl` por flujo de nfstream.

Solo lleva los campos del contrato (`contract/v1/traffic_flow.schema.json`),
nunca las features del modelo. Los extremos van orientados cliente -> servidor
con el mismo criterio que las alertas (`live.is_swapped`); si se intercambian,
también se intercambian MACs, bytes y paquetes. La fila no se modifica.
"""

from __future__ import annotations

from typing import Any

# Import del módulo (no de nombres) para evitar el ciclo con `nids.live`, que
# importa este módulo: los atributos se resuelven al llamar.
from nids import live

# `expiration_id` de nfstream -> motivo de fin del flujo en el contrato.
_EXPIRATION = {0: "inactividad", 1: "corte"}
_EXPIRATION_OTHER = "fin"


def traffic_record(row: dict[str, Any], flow_id: str, in_scope: bool) -> dict:
    """Línea de `traffic.flows.jsonl` para la fila `row` de nfstream."""
    src = (str(row["src_ip"]), live._port(row["src_port"]), str(row["src_mac"]))
    dst = (str(row["dst_ip"]), live._port(row["dst_port"]), str(row["dst_mac"]))
    up = (int(row["src2dst_bytes"]), int(row["src2dst_packets"]))
    down = (int(row["dst2src_bytes"]), int(row["dst2src_packets"]))
    if live.is_swapped(row):
        src, dst = dst, src
        up, down = down, up
    return {
        "flow_id": flow_id,
        "first_ts": live._ts_iso(row["bidirectional_first_seen_ms"]),
        "last_ts": live._ts_iso(row["bidirectional_last_seen_ms"]),
        "src_ip": src[0],
        "src_port": src[1],
        "src_mac": src[2],
        "dst_ip": dst[0],
        "dst_port": dst[1],
        "dst_mac": dst[2],
        "protocol": int(row["protocol"]),
        "ip_version": int(row["ip_version"]),
        "src2dst_bytes": up[0],
        "dst2src_bytes": down[0],
        "src2dst_packets": up[1],
        "dst2src_packets": down[1],
        "in_scope": bool(in_scope),
        "expiration": _EXPIRATION.get(int(row["expiration_id"]), _EXPIRATION_OTHER),
    }
