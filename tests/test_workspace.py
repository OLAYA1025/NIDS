"""Espacio de trabajo del equipo: PostgreSQL en Docker, .env.example y carpetas."""

import subprocess
import tomllib
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parent.parent

BACKEND_VARS = (
    "DATABASE_URL",
    "NIDS_DATA_DIR",
    "NIDS_BIND",
    "NIDS_GEOIP_COUNTRY",
    "NIDS_GEOIP_ASN",
    "NIDS_OUI_FILE",
    "NIDS_LAN_SUBNET",
)


def _compose():
    return yaml.safe_load((ROOT / "docker-compose.yml").read_text(encoding="utf-8"))


def _env_example():
    values = {}
    for line in (ROOT / ".env.example").read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        key, _, value = line.partition("=")
        values[key.strip()] = value.strip()
    return values


def test_compose_postgres_pinned_and_local_only():
    db = _compose()["services"]["db"]
    assert db["image"] == "postgres:17"
    assert db["ports"] == ["127.0.0.1:5432:5432"]
    test_cmd = db["healthcheck"]["test"]
    joined = test_cmd if isinstance(test_cmd, str) else " ".join(test_cmd)
    assert "pg_isready" in joined


def test_compose_uses_env_and_named_volume():
    compose = _compose()
    db = compose["services"]["db"]
    env = db["environment"]
    if isinstance(env, list):
        env = dict(item.split("=", 1) for item in env)
    for var in ("POSTGRES_USER", "POSTGRES_PASSWORD", "POSTGRES_DB"):
        assert env[var] == f"${{{var}}}", f"{var} debe venir de .env"
    assert "nids-pg" in compose["volumes"]
    assert any(str(v).startswith("nids-pg:") for v in db["volumes"])


def test_env_example_has_all_backend_vars():
    values = _env_example()
    for var in BACKEND_VARS + ("POSTGRES_USER", "POSTGRES_PASSWORD", "POSTGRES_DB"):
        assert var in values, f"falta {var} en .env.example"
    assert values["NIDS_BIND"] == "127.0.0.1:8080"
    assert values["NIDS_LAN_SUBNET"] == "192.168.50.0/24"
    assert values["NIDS_DATA_DIR"] == "data/sample"
    assert values["DATABASE_URL"] == "postgres://nids:solo_desarrollo@127.0.0.1:5432/nids"


def test_env_is_gitignored():
    ignored = subprocess.run(
        ["git", "check-ignore", "-q", ".env"], cwd=ROOT, check=False
    )
    assert ignored.returncode == 0, ".env debe estar en .gitignore"
    example = subprocess.run(
        ["git", "check-ignore", "-q", ".env.example"], cwd=ROOT, check=False
    )
    assert example.returncode == 1, ".env.example sí se versiona"


def test_team_folders_have_readme():
    # Comando de arranque que debe documentar cada README: el backend aún no
    # existe (cómo crear el esqueleto); el frontend ya existe (cómo instalarlo).
    cases = {
        "backend": ("guia-backend.md", "cargo new --name nids-backend ."),
        "frontend": ("guia-frontend.md", "npm ci"),
    }
    for folder, (guide, command) in cases.items():
        readme = ROOT / folder / "README.md"
        assert readme.is_file(), f"falta {folder}/README.md"
        text = readme.read_text(encoding="utf-8")
        assert f"../docs/fase2/{guide}" in text
        assert command in text


def test_matplotlib_is_a_main_dependency():
    """nids.results y nids.explain dibujan siempre: matplotlib debe instalarse con `uv sync`."""
    data = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))
    names = [d.split(">")[0].split("=")[0].split("<")[0].strip() for d in data["project"]["dependencies"]]
    assert "matplotlib" in names
