"""Configuración única del NIDS.

Todo lo que debe ser idéntico entre entrenamiento y captura en vivo vive aquí:
timeouts de nfstream, columnas de *features* y clases.
"""

# --- Red (ver AGENTS.md / Global Constraints del plan) ---
WAN_IFACE = "enp0s20f0u1u2c2"
AP_IFACE = "wlp0s20f3"
LAN_BRIDGE = "br-nids"
LAN_SUBNET = "192.168.50.0/24"

# --- Timeouts de nfstream (segundos) ---
# Se usan EXACTAMENTE igual al reprocesar los PCAP de entrenamiento y en la
# captura en vivo; si cambian, hay que regenerar el dataset y reentrenar.
# Los valores por defecto de nfstream (120 s / 1800 s) retrasan demasiado las
# alertas en vivo: un flujo solo se emite al expirar.
IDLE_TIMEOUT_S: int = 15  # flujo inactivo este tiempo -> se cierra y se emite
ACTIVE_TIMEOUT_S: int = 120  # flujo largo -> se corta y se emite cada 120 s

# --- Clases (el índice es la etiqueta numérica del modelo) ---
CLASSES: list[str] = ["Benigno", "PortScan", "DoS", "DDoS", "FuerzaBruta"]

# --- Columnas de features ---
# Derivadas de nfstream 6.6.0 ejecutando NFStreamer(statistical_analysis=True)
# sobre un pcap sintético y listando df.columns (en nfstream 6.x el parámetro
# se llama `statistical_analysis`, no `statistics`). Se excluyen:
#   - identificadores y topología: id, expiration_id, src/dst_ip, src/dst_mac,
#     src/dst_oui, src_port, dst_port (este último solo con use_dst_port=True),
#     vlan_id, tunnel_id;
#   - marcas de tiempo: *_first_seen_ms, *_last_seen_ms;
#   - campos de DPI (n_dissections > 0): application_name,
#     application_category_name, application_is_guessed,
#     application_confidence, requested_server_name, client_fingerprint,
#     server_fingerprint, user_agent, content_type.
# Se conserva el orden de columnas de nfstream.
_DIRECTIONS = ("bidirectional", "src2dst", "dst2src")
_TCP_FLAGS = ("syn", "cwr", "ece", "urg", "ack", "psh", "rst", "fin")

FEATURE_COLUMNS: list[str] = (
    ["protocol", "ip_version"]
    + [f"{d}_{m}" for d in _DIRECTIONS for m in ("duration_ms", "packets", "bytes")]
    + [f"{d}_{s}_ps" for d in _DIRECTIONS for s in ("min", "mean", "stddev", "max")]
    + [f"{d}_{s}_piat_ms" for d in _DIRECTIONS for s in ("min", "mean", "stddev", "max")]
    + [f"{d}_{f}_packets" for d in _DIRECTIONS for f in _TCP_FLAGS]
)


def feature_columns(use_dst_port: bool = False) -> list[str]:
    """Columnas de entrada del modelo. `dst_port` es un experimento aparte."""
    cols = list(FEATURE_COLUMNS)
    if use_dst_port:
        cols.append("dst_port")
    return cols
