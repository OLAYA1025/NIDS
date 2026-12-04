"""Formato de horas del contrato: ISO 8601 en UTC con milisegundos y sufijo Z.

Lo usan `nids.live` (alertas y tráfico) y `nids.collect` (DNS y concesiones),
así que el formato está en un solo sitio. Este módulo no importa nada pesado:
el colector no necesita cargar PyTorch para formatear una hora.
"""

from datetime import UTC, datetime


def ts_iso(ms) -> str:
    """Milisegundos desde epoch -> ISO 8601 en UTC con sufijo Z."""
    dt = datetime.fromtimestamp(int(ms) / 1000, tz=UTC)
    return dt.isoformat(timespec="milliseconds").replace("+00:00", "Z")
