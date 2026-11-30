#!/usr/bin/env bash
# attacker-ns.sh: crea un "atacante" local de laboratorio: un network namespace
# llamado "atk" conectado al bridge br-nids con un veth. Así el tráfico de ataque
# entra por la LAN del NIDS sin necesitar un segundo equipo.
#
#   br-nids --- veth-atk-h   (lado del host, dentro del bridge)
#                  ~~~~~~
#   namespace atk --- veth-atk  192.168.50.200/24, ruta por defecto vía 192.168.50.1
#
# Uso:  sudo scripts/attacker-ns.sh up   [--dry-run] [--bridge br-nids] [--ip 192.168.50.200/24] [--gw 192.168.50.1]
#       sudo scripts/attacker-ns.sh down [--dry-run]
#       scripts/attacker-ns.sh up --dry-run          # solo imprime los comandos, sin root
#
# Solo los ataques de prueba deben lanzarse dentro de este namespace y contra
# equipos propios (el PC con br-nids). Ver docs/runbook-live-validation.md.
# "down" es idempotente: no falla si el namespace o el veth no existen.
# Requiere antes: sudo scripts/net-up.sh (crea br-nids).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

NS="atk"
HOST_VETH="veth-atk-h"
NS_VETH="veth-atk"
MODE=""
DRY_RUN=0
BRIDGE="br-nids"
ATK_ADDR="192.168.50.200/24"
GW_IP="192.168.50.1"
CHANGED=0
DONE=0
# Gancho de tests: simula que falla el comando cuyo nombre coincide (p. ej. ip).
# Solo se acepta junto con --dry-run.
FAIL_AT="${NIDS_TEST_FAIL_AT:-}"

die() { echo "ERROR: $*" >&2; exit 1; }
warn() { echo "AVISO: $*" >&2; }

usage() {
    sed -n '/^# Uso:/,+2p' "$0" | sed 's/^# \{0,1\}//'
}

# Todo comando que cambia el sistema pasa por aquí: en dry-run solo se imprime.
run() {
    if (( DRY_RUN )); then
        echo "+ $*"
        if [[ -n $FAIL_AT && $1 == "$FAIL_AT" ]]; then
            echo "# NIDS_TEST_FAIL_AT: se simula que '$1' falla"
            return 1
        fi
        return 0
    fi
    echo "+ $*"
    "$@"
}

while (( $# )); do
    case "$1" in
        up|down) MODE="$1" ;;
        --dry-run) DRY_RUN=1 ;;
        --bridge) [[ $# -ge 2 ]] || die "--bridge necesita un valor"; BRIDGE="$2"; shift ;;
        --ip) [[ $# -ge 2 ]] || die "--ip necesita un valor"; ATK_ADDR="$2"; shift ;;
        --gw) [[ $# -ge 2 ]] || die "--gw necesita un valor"; GW_IP="$2"; shift ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "opción desconocida: $1" ;;
    esac
    shift
done

[[ -n $MODE ]] || { usage >&2; die "falta la acción: up o down"; }

# --- Validación (antes de cambiar nada) ---
IPV4_RE='^([0-9]{1,3}\.){3}[0-9]{1,3}$'
[[ $ATK_ADDR =~ ^([0-9]{1,3}\.){3}[0-9]{1,3}/[0-9]{1,2}$ ]] || die "--ip debe ser IPv4 con prefijo, p. ej. 192.168.50.200/24"
[[ $GW_IP =~ $IPV4_RE ]] || die "--gw debe ser una IPv4, p. ej. 192.168.50.1"
[[ $BRIDGE =~ ^[A-Za-z0-9_.-]{1,15}$ ]] || die "nombre de bridge no válido: $BRIDGE"

if [[ -n $FAIL_AT ]] && (( ! DRY_RUN )); then
    die "NIDS_TEST_FAIL_AT solo se permite con --dry-run"
fi

if (( ! DRY_RUN )); then
    [[ $EUID -eq 0 ]] || die "el modo real necesita root: sudo $0 $MODE ... (o prueba con --dry-run)"
    command -v ip >/dev/null || die "no se encuentra 'ip'; instálalo antes de continuar"
fi

# --- Reglas de estado ---
netns_exists() { ip netns list 2>/dev/null | awk '{print $1}' | grep -qx "$NS"; }
link_exists() { ip link show "$1" >/dev/null 2>&1; }

# Reversión: se arma tras la validación, así que un fallo de validación no revierte
# nada. Se usa EXIT (no ERR) porque bash no hereda la trampa ERR en funciones.
rollback() {
    local rc=$?
    trap - EXIT INT TERM
    (( DONE )) && exit "$rc"
    if (( CHANGED )); then
        warn "falló un paso; revirtiendo con attacker-ns.sh down"
        if (( DRY_RUN )); then
            NIDS_TEST_FAIL_AT= bash "$SCRIPT_DIR/attacker-ns.sh" down --dry-run || true
        else
            bash "$SCRIPT_DIR/attacker-ns.sh" down || true
        fi
    fi
    (( rc != 0 )) || rc=1
    exit "$rc"
}

# --- down ---
if [[ $MODE == down ]]; then
    if (( DRY_RUN )); then
        echo "# modo --dry-run: no se ejecuta nada, solo se muestran los comandos"
        run ip netns del "$NS"
        run ip link del "$HOST_VETH"
        echo "Namespace de atacante eliminado."
        exit 0
    fi
    # Borrar el namespace destruye NS_VETH y, con él, su pareja HOST_VETH.
    if netns_exists; then
        run ip netns del "$NS"
    else
        echo "# namespace $NS: no existe, nada que borrar"
    fi
    # Por si quedó el veth del host huérfano (idempotente).
    if link_exists "$HOST_VETH"; then
        run ip link del "$HOST_VETH"
    else
        echo "# $HOST_VETH: no existe, nada que borrar"
    fi
    echo "Namespace de atacante eliminado."
    exit 0
fi

# --- up ---
if (( DRY_RUN )); then
    echo "# modo --dry-run: no se ejecuta nada, solo se muestran los comandos"
    warn "en dry-run no se comprueba que $BRIDGE exista ni que $NS no exista todavía"
else
    link_exists "$BRIDGE" || die "no existe el bridge $BRIDGE; ejecuta primero: sudo scripts/net-up.sh --pass CLAVE"
    netns_exists && die "ya existe el namespace $NS; ejecuta primero: sudo scripts/attacker-ns.sh down"
    link_exists "$HOST_VETH" && die "ya existe $HOST_VETH; ejecuta primero: sudo scripts/attacker-ns.sh down"
fi

trap rollback EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

CHANGED=1
run ip netns add "$NS"
run ip link add "$HOST_VETH" type veth peer name "$NS_VETH"
run ip link set "$HOST_VETH" master "$BRIDGE"
run ip link set "$HOST_VETH" up
run ip link set "$NS_VETH" netns "$NS"
run ip -n "$NS" addr add "$ATK_ADDR" dev "$NS_VETH"
run ip -n "$NS" link set "$NS_VETH" up
run ip -n "$NS" link set lo up
run ip -n "$NS" route add default via "$GW_IP"

# Offloads de los dos extremos del veth: con GRO/GSO/TSO activos la captura en
# br-nids vería paquetes de hasta 64 KB, más grandes que los del entrenamiento
# (CIC-IDS2017, nunca más de la MTU). Un fallo solo avisa: no revierte nada.
# No hace falta restaurarlos: el veth se borra en "down".
if (( DRY_RUN )) || command -v ethtool >/dev/null; then
    for feat in gro gso tso; do
        run ethtool -K "$HOST_VETH" "$feat" off \
            || warn "no se pudo desactivar el offload $feat en $HOST_VETH; se continúa"
        run ip netns exec "$NS" ethtool -K "$NS_VETH" "$feat" off \
            || warn "no se pudo desactivar el offload $feat en $NS_VETH (namespace $NS); se continúa"
    done
else
    warn "ethtool no está instalado; no se desactivan los offloads del veth (la captura puede ver paquetes mayores que en el entrenamiento)"
fi

DONE=1
trap - INT TERM
echo "Listo: namespace $NS con $ATK_ADDR en $BRIDGE, puerta de enlace $GW_IP."
echo "Para lanzar un comando desde el atacante: sudo ip netns exec $NS <comando>"
echo "Para deshacerlo: sudo $SCRIPT_DIR/attacker-ns.sh down"
