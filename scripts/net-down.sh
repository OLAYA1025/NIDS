#!/usr/bin/env bash
# net-down.sh: deshace todo lo que hizo net-up.sh. Idempotente: tolera que nada exista.
#
# Uso:  sudo scripts/net-down.sh [--ap IF]
#       scripts/net-down.sh --dry-run [--ap IF]   # solo imprime los comandos, sin root
#
# Solo borra la tabla nft "inet nids", el bridge br-nids y los procesos cuyos pid
# están en /run/nids/. Nunca hace "flush ruleset" ni usa iptables.
set -euo pipefail

DRY_RUN=0
AP="wlp0s20f3"
BRIDGE="br-nids"
RUN_DIR="/run/nids"
STATE_FILE="$RUN_DIR/state"
OFFLOAD_STATE="$RUN_DIR/offloads"

die() { echo "ERROR: $*" >&2; exit 1; }
warn() { echo "AVISO: $*" >&2; }

usage() {
    sed -n '4,5p' "$0" | sed 's/^# \{0,1\}//'
}

# En dry-run solo imprime; en modo real ejecuta y nunca aborta si el comando falla.
run() {
    echo "+ $*"
    if (( DRY_RUN )); then
        return 0
    fi
    "$@" || warn "falló (se ignora): $*"
}

while (( $# )); do
    case "$1" in
        --dry-run) DRY_RUN=1 ;;
        --ap) [[ $# -ge 2 ]] || die "--ap necesita un valor"; AP="$2"; shift ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "opción desconocida: $1" ;;
    esac
    shift
done

[[ $AP =~ ^[A-Za-z0-9_.-]{1,15}$ ]] || die "nombre de interfaz AP no válido: $AP"

if (( ! DRY_RUN )); then
    [[ $EUID -eq 0 ]] || die "el modo real necesita root: sudo $0 (o prueba con --dry-run)"
else
    echo "# modo --dry-run: no se ejecuta nada, solo se muestran los comandos"
fi

# Detiene el proceso del pid file solo si sigue vivo y es el programa esperado.
stop_pidfile() {
    local name="$1" pidfile="$RUN_DIR/$1.pid" pid
    if (( DRY_RUN )); then
        echo "+ kill \$(cat $pidfile)   # solo si el proceso existe y es $name"
        return 0
    fi
    [[ -f $pidfile ]] || { echo "# $name: sin $pidfile, nada que detener"; return 0; }
    pid="$(cat "$pidfile" 2>/dev/null || true)"
    if [[ $pid =~ ^[0-9]+$ ]] && [[ "$(cat "/proc/$pid/comm" 2>/dev/null || true)" == "$name" ]]; then
        run kill "$pid"
        for _ in 1 2 3 4 5 6 7 8 9 10; do
            [[ -d /proc/$pid ]] || break
            sleep 0.5
        done
    else
        echo "# $name: el pid de $pidfile ya no corresponde a $name"
    fi
    run rm -f "$pidfile"
}

# 1. Procesos propios.
stop_pidfile hostapd
stop_pidfile dnsmasq

# 2. Tabla nft propia (solo inet nids).
if (( DRY_RUN )) || nft list table inet nids >/dev/null 2>&1; then
    run nft delete table inet nids
else
    echo "# tabla inet nids: no existe"
fi

# 3. Bridge.
if (( DRY_RUN )) || ip link show "$BRIDGE" >/dev/null 2>&1; then
    run ip link set "$BRIDGE" down
    run ip link del "$BRIDGE"
else
    echo "# $BRIDGE: no existe"
fi

# 4. ip_forward previo.
if (( DRY_RUN )); then
    echo "+ sysctl -w net.ipv4.ip_forward=<valor guardado en $STATE_FILE>   # si existe"
elif [[ -f $STATE_FILE ]]; then
    prev="$(sed -n 's/^ip_forward=\([01]\)$/\1/p' "$STATE_FILE")"
    if [[ -n $prev ]]; then
        run sysctl -w "net.ipv4.ip_forward=$prev"
    else
        warn "$STATE_FILE no tiene un valor válido; ip_forward se deja como está"
    fi
else
    echo "# sin $STATE_FILE: ip_forward se deja como está"
fi

# 4b. Offloads de la NIC que desactivó net-up.sh (solo WAN y AP: br-nids ya
# se ha borrado). Cada línea del archivo es "<interfaz> <feature> <on|off>".
if (( DRY_RUN )); then
    echo "+ ethtool -K <interfaz> <feature> <valor guardado en $OFFLOAD_STATE>   # si existe"
elif [[ ! -f $OFFLOAD_STATE ]]; then
    echo "# sin $OFFLOAD_STATE: no hay offloads que restaurar"
elif ! command -v ethtool >/dev/null; then
    warn "ethtool no está instalado; no se restauran los offloads guardados en $OFFLOAD_STATE"
else
    while read -r iface feat value _; do
        if [[ $iface == "$BRIDGE" ]]; then
            continue  # el bridge ya no existe: no hay nada que restaurar
        fi
        if [[ $iface =~ ^[A-Za-z0-9_.-]{1,15}$ \
              && $feat =~ ^(gro|lro|gso|tso)$ && $value =~ ^(on|off)$ ]]; then
            if ip link show "$iface" >/dev/null 2>&1; then
                run ethtool -K "$iface" "$feat" "$value"
            else
                echo "# $iface: no existe; no se restaura $feat"
            fi
        elif [[ -n $iface ]]; then
            warn "línea no válida en $OFFLOAD_STATE (se ignora): $iface $feat $value"
        fi
    done < "$OFFLOAD_STATE"
fi

# 5. Devolver la interfaz Wi-Fi a NetworkManager.
if (( DRY_RUN )) || command -v nmcli >/dev/null; then
    run nmcli device set "$AP" managed yes
fi

# 6. Archivos temporales (solo los nuestros).
if (( DRY_RUN )) || [[ -d $RUN_DIR ]]; then
    run rm -f "$RUN_DIR/hostapd.conf" "$RUN_DIR/dnsmasq.conf" "$RUN_DIR/dnsmasq.leases" \
        "$RUN_DIR/dnsmasq.log" "$RUN_DIR/nids.nft" "$STATE_FILE" "$OFFLOAD_STATE"
    run rmdir "$RUN_DIR"
fi

echo "Red NIDS desmontada."
