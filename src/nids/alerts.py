"""Escritura de alertas: una línea JSON por alerta (formato JSONL)."""

from __future__ import annotations

import json
import os
from datetime import datetime
from collections.abc import Callable
from pathlib import Path


class AlertWriter:
    """Añade alertas a un archivo JSONL y, si `echo`, las muestra en consola.

    Acepta dos tipos de alerta:

    - Por flujo: claves `ts`, `src_ip`, `src_port`, `dst_ip`, `dst_port`,
      `protocol`, `label` y `confidence`.
    - Agregada (`type == "agregada"`, ver `nids.aggregate`): se muestra como
      `[ATAQUE] ...`. `window_s` es la ventana de agregación que se imprime:
      un número, o una función `etiqueta -> segundos` (ventana por clase). Si
      no se da, se usa el tiempo entre el primer y el último flujo. Si la
      alerta lleva `target`, se muestra "desde <ip> contra <target>".

    Se vuelca a disco tras cada escritura para que otro proceso (p. ej.
    `tail -f`) la vea al momento. Si el fichero no existía, se deja con
    permisos `0o644` (lo lee el colector, que puede ser otro usuario); un
    fichero que ya existía conserva los suyos.
    """

    FILE_MODE = 0o644

    def __init__(
        self,
        path: str,
        echo: bool = True,
        window_s: float | Callable[[str], float] | None = None,
    ):
        p = Path(path)
        p.parent.mkdir(parents=True, exist_ok=True)
        created = not p.exists()
        self._file = p.open("a", encoding="utf-8")
        if created:
            os.chmod(p, self.FILE_MODE)
        self._echo = echo
        self._window_s = window_s

    def write(self, alert: dict) -> None:
        self._file.write(json.dumps(alert, ensure_ascii=False) + "\n")
        self._file.flush()
        if not self._echo:
            return
        if alert.get("type") == "agregada":
            print(self._format_aggregated(alert), flush=True)
        else:
            print(
                f"[ALERTA] {alert['ts']} {alert['label']} ({alert['confidence']:.2f}) "
                f"{alert['src_ip']}:{alert['src_port']} -> {alert['dst_ip']}:{alert['dst_port']} "
                f"proto={alert['protocol']}",
                flush=True,
            )

    def _format_aggregated(self, a: dict) -> str:
        if self._window_s is not None:
            w = self._window_s(a["label"]) if callable(self._window_s) else self._window_s
            window = f"{w:g}"
        else:
            span = datetime.fromisoformat(a["last_ts"]) - datetime.fromisoformat(a["first_ts"])
            window = f"{span.total_seconds():.1f}"
        direction = "desde" if a["role"] == "origen" else "hacia"
        who = f"{a['ip']} contra {a['target']}" if "target" in a else a["ip"]
        ports = ", ".join(str(p) for p in a["dst_ports"])
        return (
            f"[ATAQUE] {a['ts']} {a['label']} {direction} {who}: {a['flows']} flujos "
            f"en {window}s (confianza media {a['confidence']:.2f}, puertos {ports})"
        )

    def close(self) -> None:
        if not self._file.closed:
            self._file.close()

    def __enter__(self) -> AlertWriter:
        return self

    def __exit__(self, *exc) -> None:
        self.close()
