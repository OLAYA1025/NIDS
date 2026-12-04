"""Contrato v1 entre el detector y el backend: ficheros JSONL y sus esquemas.

Cada fichero que escriben `nids.live` y `nids.collect` tiene un JSON Schema
(draft 2020-12) en `contract/v1/`. Este módulo carga esos esquemas y valida
registros sueltos o ficheros enteros. Los esquemas admiten campos extra, así
que añadir un campo no rompe el contrato; quitarlo o renombrarlo sí.

Uso desde la línea de órdenes:

    uv run python -m nids.contract check DIR

valida los ficheros del contrato que haya en DIR.
"""

import argparse
import json
import sys
from collections.abc import Sequence
from functools import cache
from pathlib import Path

from jsonschema import Draft202012Validator

CONTRACT_DIR = Path(__file__).resolve().parent.parent.parent / "contract" / "v1"

# Nombre lógico -> nombre fijo del fichero JSONL.
FILES: dict[str, str] = {
    "alerts": "alerts.jsonl",
    "flow_alerts": "alerts.flows.jsonl",
    "lowconf": "alerts.lowconf.jsonl",
    "traffic": "traffic.flows.jsonl",
    "dns": "dns.jsonl",
    "leases": "leases.jsonl",
}

# Nombre de fichero -> esquema que lo describe.
SCHEMA_OF: dict[str, str] = {
    "alerts.jsonl": "alert.schema.json",
    "alerts.flows.jsonl": "flow_alert.schema.json",
    "alerts.lowconf.jsonl": "flow_alert.schema.json",
    "traffic.flows.jsonl": "traffic_flow.schema.json",
    "dns.jsonl": "dns.schema.json",
    "leases.jsonl": "lease.schema.json",
}


def load_schema(filename: str) -> dict:
    """Esquema JSON de `contract/v1/` por su nombre (p. ej. `alert.schema.json`)."""
    return json.loads((CONTRACT_DIR / filename).read_text(encoding="utf-8"))


@cache
def _validator(filename: str) -> Draft202012Validator:
    schema = load_schema(SCHEMA_OF[filename])
    # Sin format_checker, `format` (uuid, ipv4, ipv6) solo sería una anotación.
    return Draft202012Validator(schema, format_checker=Draft202012Validator.FORMAT_CHECKER)


def validate_record(filename: str, record: dict) -> None:
    """Valida una línea ya decodificada del fichero `filename` del contrato.

    Lanza `jsonschema.ValidationError` si no cumple el esquema y `KeyError` si
    `filename` no es un fichero del contrato.
    """
    _validator(filename).validate(record)


def validate_file(path: Path) -> int:
    """Valida un JSONL entero; el esquema se elige por `path.name`.

    Devuelve el número de líneas válidas (las líneas vacías no cuentan). En la
    primera línea inválida lanza `ValueError("<fichero>:<línea>: <mensaje>")`.
    """
    path = Path(path)
    validator = _validator(path.name)
    count = 0
    with path.open(encoding="utf-8") as f:
        for lineno, line in enumerate(f, start=1):
            if not line.strip():
                continue
            try:
                record = json.loads(line)
            except json.JSONDecodeError as e:
                raise ValueError(f"{path.name}:{lineno}: JSON inválido: {e}") from e
            error = next(iter(validator.iter_errors(record)), None)
            if error is not None:
                where = "/".join(str(p) for p in error.absolute_path) or "(raíz)"
                raise ValueError(f"{path.name}:{lineno}: {where}: {error.message}")
            count += 1
    return count


def _check(directory: Path) -> int:
    failed = False
    for filename in FILES.values():
        path = directory / filename
        if not path.is_file():
            continue
        try:
            n = validate_file(path)
        except ValueError as e:
            print(e, file=sys.stderr)
            failed = True
        else:
            print(f"{filename}: {n} líneas OK")
    return 1 if failed else 0


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="python -m nids.contract", description="Contrato v1 del NIDS")
    sub = p.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("check", help="valida los ficheros del contrato presentes en DIR")
    c.add_argument("dir", type=Path, metavar="DIR")
    return p


def main(argv: Sequence[str] | None = None) -> int:
    args = _parser().parse_args(argv)
    if args.cmd == "check":
        return _check(args.dir)
    return 2


if __name__ == "__main__":
    sys.exit(main())
