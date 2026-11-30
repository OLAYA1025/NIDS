"""Tests de los scripts de red. Solo se ejecutan en --dry-run (sin root).

El único test en modo real es el de la passphrase, que debe abortar antes de
ejecutar ningún comando.
"""

import shutil
import subprocess
from pathlib import Path

import pytest

SCRIPTS = Path(__file__).resolve().parent.parent / "scripts"
NET_UP = SCRIPTS / "net-up.sh"
NET_DOWN = SCRIPTS / "net-down.sh"


def run(script: Path, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["bash", str(script), *args],
        capture_output=True,
        text=True,
        timeout=30,
    )


def test_up_dry_run_lists_expected_steps():
    r = run(NET_UP, "--dry-run", "--pass", "x12345678")
    assert r.returncode == 0, r.stderr
    out = r.stdout
    assert "+ ip link add name br-nids type bridge" in out
    assert "192.168.50.1/24" in out
    assert "hostapd" in out
    assert "dnsmasq" in out
    assert "table inet nids" in out
    assert "nmcli device set wlp0s20f3 managed no" in out


def test_up_dry_run_never_touches_foreign_tables():
    r = run(NET_UP, "--dry-run", "--pass", "x12345678")
    assert r.returncode == 0, r.stderr
    combined = r.stdout + r.stderr
    assert "flush ruleset" not in combined
    assert "iptables" not in combined


def test_up_dry_run_without_pass_is_allowed():
    r = run(NET_UP, "--dry-run")
    assert r.returncode == 0, r.stderr


def test_up_dry_run_respects_overrides():
    r = run(NET_UP, "--dry-run", "--pass", "x12345678", "--ssid", "MiLab",
            "--wan", "eth9", "--ap", "wlan9", "--country", "ES")
    assert r.returncode == 0, r.stderr
    assert "ssid=MiLab" in r.stdout
    assert 'oifname "eth9"' in r.stdout
    assert "interface=wlan9" in r.stdout
    assert "country_code=ES" in r.stdout


def test_down_dry_run_is_idempotent():
    for _ in range(2):
        r = run(NET_DOWN, "--dry-run")
        assert r.returncode == 0, r.stderr
        assert "+ nft delete table inet nids" in r.stdout
        assert "flush ruleset" not in r.stdout
        assert "iptables" not in r.stdout


def test_up_requires_passphrase_in_real_mode():
    r = run(NET_UP)
    assert r.returncode != 0
    assert "+ " not in r.stdout  # no se ejecutó ni anunció ningún comando


def test_up_rejects_short_passphrase_in_real_mode():
    r = run(NET_UP, "--pass", "corta")
    assert r.returncode != 0
    assert "+ " not in r.stdout


def test_unknown_option_fails():
    assert run(NET_UP, "--dry-run", "--bogus").returncode != 0
    assert run(NET_DOWN, "--dry-run", "--bogus").returncode != 0


@pytest.mark.parametrize("script", [NET_UP, NET_DOWN])
def test_syntax(script: Path):
    assert subprocess.run(["bash", "-n", str(script)]).returncode == 0
    if shutil.which("shellcheck"):
        assert subprocess.run(["shellcheck", str(script)]).returncode == 0
