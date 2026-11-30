"""Tests de los scripts de red. Solo se ejecutan en --dry-run (sin root).

El único test en modo real es el de la passphrase, que debe abortar antes de
ejecutar ningún comando. Los fallos de un paso se simulan con
NIDS_TEST_FAIL_AT=<comando>, que solo funciona junto con --dry-run.
"""

import os
import shutil
import subprocess
from pathlib import Path

import pytest

SCRIPTS = Path(__file__).resolve().parent.parent / "scripts"
NET_UP = SCRIPTS / "net-up.sh"
NET_DOWN = SCRIPTS / "net-down.sh"


def run(script: Path, *args: str, env: dict | None = None) -> subprocess.CompletedProcess:
    full_env = {**os.environ, **env} if env is not None else None
    return subprocess.run(
        ["bash", str(script), *args],
        capture_output=True,
        text=True,
        timeout=30,
        env=full_env,
    )


ROLLBACK_MARKER = "+ nft delete table inet nids"  # lo imprime net-down.sh --dry-run


@pytest.mark.parametrize("step", ["hostapd", "nft", "ip", "dnsmasq"])
def test_up_failed_step_runs_rollback(step: str):
    r = run(NET_UP, "--dry-run", "--pass", "x12345678",
            env={"NIDS_TEST_FAIL_AT": step})
    assert r.returncode != 0
    assert "revirtiendo" in r.stderr
    assert ROLLBACK_MARKER in r.stdout
    assert "Listo:" not in r.stdout


def test_up_rollback_passes_ap_override():
    r = run(NET_UP, "--dry-run", "--pass", "x12345678", "--ap", "wlan9",
            env={"NIDS_TEST_FAIL_AT": "hostapd"})
    assert r.returncode != 0
    assert "nmcli device set wlan9 managed yes" in r.stdout


def test_up_successful_dry_run_does_not_rollback():
    r = run(NET_UP, "--dry-run", "--pass", "x12345678")
    assert r.returncode == 0, r.stderr
    assert "revirtiendo" not in r.stderr
    assert ROLLBACK_MARKER not in r.stdout
    assert "managed yes" not in r.stdout


def test_up_validation_failure_does_not_rollback():
    r = run(NET_UP, "--dry-run", "--pass", "corta",
            env={"NIDS_TEST_FAIL_AT": "hostapd"})
    assert r.returncode != 0
    assert "revirtiendo" not in r.stderr
    assert "+ " not in r.stdout


def test_up_test_hook_refused_in_real_mode():
    r = run(NET_UP, "--pass", "x12345678", env={"NIDS_TEST_FAIL_AT": "hostapd"})
    assert r.returncode != 0
    assert "NIDS_TEST_FAIL_AT" in r.stderr
    assert "+ " not in r.stdout
    assert "revirtiendo" not in r.stderr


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


# --- attacker-ns.sh: namespace atk conectado a br-nids (Tarea 9) ---

ATTACKER_NS = SCRIPTS / "attacker-ns.sh"


def test_attacker_ns_dry_run_lists_veth_and_namespace():
    r = run(ATTACKER_NS, "up", "--dry-run")
    assert r.returncode == 0, r.stderr
    out = r.stdout
    assert "+ ip netns add atk" in out
    assert "veth-atk-h" in out and "veth-atk" in out
    assert "master br-nids" in out
    assert "192.168.50.200/24" in out
    assert "default via 192.168.50.1" in out


def test_attacker_ns_down_dry_run_idempotent():
    for _ in range(2):
        r = run(ATTACKER_NS, "down", "--dry-run")
        assert r.returncode == 0, r.stderr
        assert "+ ip netns del atk" in r.stdout
        assert "+ ip link del veth-atk-h" in r.stdout


def test_attacker_ns_up_refuses_without_root_before_changing_anything():
    if os.geteuid() == 0:
        pytest.skip("el proceso de test es root; no se puede probar el rechazo sin root")
    r = run(ATTACKER_NS, "up")
    assert r.returncode != 0
    assert "root" in r.stderr
    assert "+ " not in r.stdout  # no se ejecutó ni anunció ningún comando


def test_attacker_ns_down_refuses_without_root_in_real_mode():
    if os.geteuid() == 0:
        pytest.skip("el proceso de test es root; no se puede probar el rechazo sin root")
    r = run(ATTACKER_NS, "down")
    assert r.returncode != 0
    assert "root" in r.stderr
    assert "+ " not in r.stdout


def test_attacker_ns_failed_step_runs_rollback():
    r = run(ATTACKER_NS, "up", "--dry-run", env={"NIDS_TEST_FAIL_AT": "ip"})
    assert r.returncode != 0
    assert "revirtiendo" in r.stderr
    assert "+ ip netns del atk" in r.stdout
    assert "+ ip link del veth-atk-h" in r.stdout


def test_attacker_ns_test_hook_refused_in_real_mode():
    if os.geteuid() == 0:
        pytest.skip("el proceso de test es root")
    r = run(ATTACKER_NS, "up", env={"NIDS_TEST_FAIL_AT": "ip"})
    assert r.returncode != 0
    assert "NIDS_TEST_FAIL_AT" in r.stderr
    assert "+ " not in r.stdout


def test_attacker_ns_rejects_bad_ip():
    r = run(ATTACKER_NS, "up", "--dry-run", "--ip", "no-es-ip")
    assert r.returncode != 0
    assert "+ " not in r.stdout


def test_attacker_ns_requires_action():
    r = run(ATTACKER_NS, "--dry-run")
    assert r.returncode != 0


def test_attacker_ns_syntax():
    assert subprocess.run(["bash", "-n", str(ATTACKER_NS)]).returncode == 0
