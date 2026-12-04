"""Línea de órdenes de `nids.fakedata` (ver el docstring del paquete)."""

from __future__ import annotations

import argparse
import signal
import sys
import threading
import time
from pathlib import Path

import nids.fakedata as fd


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="python -m nids.fakedata",
        description="Datos de prueba inventados con el formato del contrato v1. "
                    "'python -m nids.fakedata examples' regenera contract/v1/examples/.")
    p.add_argument("--out-dir", type=Path, required=True,
                   help="carpeta de salida, p. ej. data/sample (nunca data/live)")
    p.add_argument("--days", type=float, default=7, help="días a generar (por defecto 7)")
    p.add_argument("--seed", type=int, default=1, help="semilla (por defecto 1)")
    p.add_argument("--scale", type=float, default=1.0,
                   help="multiplica el tráfico de fondo (por defecto 1.0)")
    p.add_argument("--live", action="store_true",
                   help="modo en directo: añade líneas con la hora actual hasta Ctrl-C")
    p.add_argument("--speed", type=float, default=1.0,
                   help="modo en directo: ritmo real multiplicado por SPEED (por defecto 1.0)")
    return p


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else list(argv)
    if argv[:1] == ["examples"]:
        if len(argv) > 1:
            raise SystemExit("uso: python -m nids.fakedata examples")
        fd.write_examples(fd.EXAMPLES_DIR)
        print(f"Ejemplos regenerados en {fd.EXAMPLES_DIR}")
        return 0
    args = _parser().parse_args(argv)
    fd.check_out_dir(args.out_dir)
    if args.live:
        stop = threading.Event()
        for sig in (signal.SIGINT, signal.SIGTERM):
            signal.signal(sig, lambda *_: stop.set())
        print(f"Datos inventados en directo en {args.out_dir} (x{args.speed:g}, Ctrl-C para parar)",
              file=sys.stderr)
        counts = fd.stream(args.out_dir, seed=args.seed, speed=args.speed, stop=stop)
    else:
        t0 = time.monotonic()
        counts = fd.generate(args.out_dir, days=args.days, seed=args.seed, scale=args.scale)
        print(f"Generado en {time.monotonic() - t0:.1f} s:", file=sys.stderr)
    for name, n in counts.items():
        print(f"{name}: {n} líneas")
    return 0
