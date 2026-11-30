"""Escritura de alertas: una línea JSON por alerta (formato JSONL)."""

from __future__ import annotations

import json
from pathlib import Path


class AlertWriter:
    """Añade alertas a un archivo JSONL y, si `echo`, las muestra en consola.

    Cada alerta es un dict con las claves `ts`, `src_ip`, `src_port`, `dst_ip`,
    `dst_port`, `protocol`, `label` y `confidence`. Se vuelca a disco tras cada
    escritura para que otro proceso (p. ej. `tail -f`) la vea al momento.
    """

    def __init__(self, path: str, echo: bool = True):
        p = Path(path)
        p.parent.mkdir(parents=True, exist_ok=True)
        self._file = p.open("a", encoding="utf-8")
        self._echo = echo

    def write(self, alert: dict) -> None:
        self._file.write(json.dumps(alert, ensure_ascii=False) + "\n")
        self._file.flush()
        if self._echo:
            print(
                f"[ALERTA] {alert['ts']} {alert['label']} ({alert['confidence']:.2f}) "
                f"{alert['src_ip']}:{alert['src_port']} -> {alert['dst_ip']}:{alert['dst_port']} "
                f"proto={alert['protocol']}",
                flush=True,
            )

    def close(self) -> None:
        if not self._file.closed:
            self._file.close()

    def __enter__(self) -> AlertWriter:
        return self

    def __exit__(self, *exc) -> None:
        self.close()
