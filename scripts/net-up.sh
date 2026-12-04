#!/usr/bin/env bash
# net-up.sh: convierte el PC en punto de acceso Wi-Fi + router NAT para el NIDS.
#
#   wlp0s20f3 (AP, hostapd) --> bridge br-nids 192.168.50.1/24 (dnsmasq DHCP/DNS)
#   br-nids --> NAT (tabla nft "inet nids") --> enp0s20f0u1u2c2 (WAN)
#
# Uso:  sudo scripts/net-up.sh --pass CLAVE [--ssid NOMBRE] [--wan IF] [--ap IF] [--country XX]
#       scripts/net-up.sh --dry-run [...]      # solo imprime los comandos, sin root
#
# Solo toca la tabla nft "inet nids". Nunca hace "flush ruleset" ni usa iptables.
# DNS: dnsmasq registra las consultas en /run/nids/dnsmasq.log (privacidad) y se le redirige el puerto 53.
# Desactiva los offloads GRO/LRO (WAN, AP) y GRO/GSO/TSO (br-nids) con ethtool y
# guarda su estado previo; net-down.sh lo restaura.
# Reversión: scripts/net-down.sh (se ejecuta sola si un paso falla).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

DRY_RUN=0
SSID="NIDS-LAB"
PASSPHRASE=""
WAN="enp0s20f0u1u2c2"
AP="wlp0s20f3"
COUNTRY="CO"
BRIDGE="br-nids"
LAN_ADDR="192.168.50.1/24"
LAN_IP="192.168.50.1"
LAN_SUBNET="192.168.50.0/24"
DHCP_RANGE="192.168.50.50,192.168.50.150,12h"
RUN_DIR="/run/nids"
CHANGED=0
DONE=0
# Gancho de tests: simula que falla el comando cuyo nombre coincide (p. ej. hostapd).
# Solo se acepta junto con --dry-run.
FAIL_AT="${NIDS_TEST_FAIL_AT:-}"

die() { echo "ERROR: $*" >&2; exit 1; }
warn() { echo "AVISO: $*" >&2; }

usage() {
    sed -n '7,8p' "$0" | sed 's/^# \{0,1\}//'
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

# Escribe un archivo en RUN_DIR (modo real) o muestra su contenido (dry-run).
# $1 = ruta, $2 = contenido real, $3 = contenido a mostrar (opcional, p. ej. sin la clave).
write_file() {
    local path="$1" content="$2" preview="${3:-$2}"
    if (( DRY_RUN )); then
        echo "+ cat > $path <<'EOF'"
        printf '%s\n' "$preview"
        echo "EOF"
        return 0
    fi
    echo "+ escribir $path"
    ( umask 077; printf '%s\n' "$content" > "$path" )
}

while (( $# )); do
    case "$1" in
        --dry-run) DRY_RUN=1 ;;
        --ssid) [[ $# -ge 2 ]] || die "--ssid necesita un valor"; SSID="$2"; shift ;;
        --pass) [[ $# -ge 2 ]] || die "--pass necesita un valor"; PASSPHRASE="$2"; shift ;;
        --wan) [[ $# -ge 2 ]] || die "--wan necesita un valor"; WAN="$2"; shift ;;
        --ap) [[ $# -ge 2 ]] || die "--ap necesita un valor"; AP="$2"; shift ;;
        --country) [[ $# -ge 2 ]] || die "--country necesita un valor"; COUNTRY="$2"; shift ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "opción desconocida: $1" ;;
    esac
    shift
done

# --- Validación (antes de cambiar nada) ---
IFACE_RE='^[A-Za-z0-9_.-]{1,15}$'
[[ $WAN =~ $IFACE_RE ]] || die "nombre de interfaz WAN no válido: $WAN"
[[ $AP =~ $IFACE_RE ]] || die "nombre de interfaz AP no válido: $AP"
[[ $COUNTRY =~ ^[A-Z]{2}$ ]] || die "--country debe ser un código de dos letras mayúsculas (p. ej. CO)"
[[ $SSID =~ ^[[:print:]]{1,32}$ ]] || die "el SSID debe tener entre 1 y 32 caracteres imprimibles"
if [[ -n $PASSPHRASE || $DRY_RUN -eq 0 ]]; then
    [[ -n $PASSPHRASE ]] || die "falta --pass (obligatoria en modo real, mínimo 8 caracteres)"
    [[ $PASSPHRASE =~ ^[[:print:]]{8,63}$ ]] \
        || die "la passphrase WPA2 debe tener entre 8 y 63 caracteres imprimibles"
fi

if [[ -n $FAIL_AT ]] && (( ! DRY_RUN )); then
    die "NIDS_TEST_FAIL_AT solo se permite con --dry-run"
fi

if (( ! DRY_RUN )); then
    [[ $EUID -eq 0 ]] || die "el modo real necesita root: sudo $0 ... (o prueba con --dry-run)"
    for bin in ip hostapd dnsmasq nft sysctl; do
        command -v "$bin" >/dev/null || die "no se encuentra '$bin'; instálalo antes de continuar"
    done
    if ip link show "$BRIDGE" >/dev/null 2>&1 || nft list table inet nids >/dev/null 2>&1; then
        die "$BRIDGE o la tabla inet nids ya existen; ejecuta primero: sudo $SCRIPT_DIR/net-down.sh"
    fi
fi

# Reversión: se arma aquí, tras la validación, así que un fallo de validación no
# revierte nada. Se usa EXIT (y no ERR) porque bash no hereda la trampa ERR en
# funciones ni subshells: con set -e el script saldría sin revertir.
# En dry-run la reversión solo imprime los comandos de net-down.sh --dry-run.
rollback() {
    local rc=$?
    trap - EXIT INT TERM
    (( DONE )) && exit "$rc"
    if (( CHANGED )); then
        warn "falló un paso; revirtiendo con net-down.sh"
        if (( DRY_RUN )); then
            bash "$SCRIPT_DIR/net-down.sh" --dry-run --ap "$AP" || true
        else
            bash "$SCRIPT_DIR/net-down.sh" --ap "$AP" || true
        fi
    fi
    (( rc != 0 )) || rc=1
    exit "$rc"
}
trap rollback EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# --- Contenido de los archivos generados ---
HOSTAPD_CONF="$RUN_DIR/hostapd.conf"
DNSMASQ_CONF="$RUN_DIR/dnsmasq.conf"
NFT_FILE="$RUN_DIR/nids.nft"
STATE_FILE="$RUN_DIR/state"
OFFLOAD_STATE="$RUN_DIR/offloads"

# Offloads de la NIC que se desactivan (ver set_offloads).
UPLINK_OFFLOADS=(gro lro)        # WAN y AP: agregación de paquetes al recibir
BRIDGE_OFFLOADS=(gro gso tso)    # br-nids: agregación y segmentación por software

# Nombre corto (ethtool -K) -> nombre largo (salida de ethtool -k).
offload_long_name() {
    case "$1" in
        gro) echo generic-receive-offload ;;
        lro) echo large-receive-offload ;;
        gso) echo generic-segmentation-offload ;;
        tso) echo tcp-segmentation-offload ;;
        *) return 1 ;;
    esac
}

# Guarda en OFFLOAD_STATE el valor actual (on/off) de las features indicadas,
# una línea "<interfaz> <feature> <on|off>" por feature. Si la interfaz ya
# tiene líneas guardadas se conservan (son el valor original). Las features
# fijas ([fixed]) no se guardan porque no se pueden cambiar.
# En dry-run solo se anuncia: no se lee ni se escribe estado.
save_offloads() {
    local iface="$1"; shift
    if (( DRY_RUN )); then
        echo "+ ethtool -k $iface   # se guardaría en $OFFLOAD_STATE el estado previo de: $*"
        return 0
    fi
    command -v ethtool >/dev/null || return 0
    if [[ -f $OFFLOAD_STATE ]] && awk -v i="$iface" '$1 == i {f = 1} END {exit !f}' "$OFFLOAD_STATE"; then
        echo "# $OFFLOAD_STATE ya tiene el estado original de $iface; se conserva"
        return 0
    fi
    local current feat long line value
    if ! current="$(ethtool -k "$iface" 2>/dev/null)"; then
        warn "no se pudo leer el estado de offloads de $iface; no se restaurará al desmontar"
        return 0
    fi
    for feat in "$@"; do
        long="$(offload_long_name "$feat")"
        line="$(grep -m1 "^$long:" <<<"$current" || true)"
        if [[ -z $line ]]; then
            echo "# $iface: ethtool no muestra $long; no se guarda"
        elif [[ $line == *"[fixed]"* ]]; then
            echo "# $iface: $long es fijo; no se guarda"
        else
            value="$(awk '{print $2}' <<<"$line")"
            [[ $value == on || $value == off ]] || continue
            ( umask 077; echo "$iface $feat $value" >> "$OFFLOAD_STATE" )
        fi
    done
}

# Desactiva offloads de una interfaz, una feature cada vez. Un fallo (feature
# no soportada o fija, o ethtool ausente) solo avisa: no revierte la red.
set_offloads() {
    local iface="$1"; shift
    local feat
    if (( ! DRY_RUN )) && ! command -v ethtool >/dev/null; then
        warn "ethtool no está instalado; no se desactivan los offloads de $iface (la captura puede ver paquetes mayores que en el entrenamiento)"
        return 0
    fi
    save_offloads "$iface" "$@"
    for feat in "$@"; do
        if ! run ethtool -K "$iface" "$feat" off; then
            warn "no se pudo desactivar el offload $feat en $iface (quizá no está soportado); se continúa"
        fi
    done
}

hostapd_conf() {
    cat <<EOF
interface=$AP
bridge=$BRIDGE
driver=nl80211
ssid=$SSID
country_code=$COUNTRY
hw_mode=g
channel=6
ieee80211n=1
wmm_enabled=1
ap_isolate=0
auth_algs=1
wpa=2
wpa_key_mgmt=WPA-PSK
rsn_pairwise=CCMP
wpa_passphrase=$1
EOF
}

DNSMASQ_CONTENT="$(cat <<EOF
interface=$BRIDGE
bind-interfaces
except-interface=lo
dhcp-range=$DHCP_RANGE
dhcp-option=option:router,$LAN_IP
dhcp-option=option:dns-server,$LAN_IP
dhcp-leasefile=$RUN_DIR/dnsmasq.leases
log-queries=extra
log-facility=$RUN_DIR/dnsmasq.log
EOF
)"

# Las dos primeras líneas hacen la carga idempotente sin tocar otras tablas:
# crean la tabla si no existe y la borran, y luego se define entera.
# prerouting redirige a dnsmasq el DNS sin cifrar (puerto 53) que va a otro
# servidor (p. ej. 8.8.8.8 fijo en el equipo); el DNS cifrado (DoH/DoT) no se toca.
NFT_CONTENT="$(cat <<EOF
table inet nids
delete table inet nids
table inet nids {
    chain prerouting {
        type nat hook prerouting priority dstnat; policy accept;
        iifname "$BRIDGE" ip daddr != $LAN_IP udp dport 53 dnat ip to $LAN_IP:53
        iifname "$BRIDGE" ip daddr != $LAN_IP tcp dport 53 dnat ip to $LAN_IP:53
    }
    chain postrouting {
        type nat hook postrouting priority srcnat; policy accept;
        ip saddr $LAN_SUBNET oifname "$WAN" masquerade
    }
    chain forward {
        type filter hook forward priority filter; policy accept;
        iifname "$BRIDGE" oifname "$WAN" accept
        iifname "$WAN" oifname "$BRIDGE" ct state established,related accept
    }
}
EOF
)"

# --- Pasos ---
warn "la interfaz $AP dejará de ser cliente Wi-Fi: este PC perderá su conexión Wi-Fi mientras el AP esté activo."
warn "NetworkManager la marcará como no gestionada (nmcli device set $AP managed no)."
(( DRY_RUN )) && echo "# modo --dry-run: no se ejecuta nada, solo se muestran los comandos"

CHANGED=1
run mkdir -p "$RUN_DIR"
run chmod 700 "$RUN_DIR"

# 1. Guardar ip_forward previo (si ya hay estado, se conserva el original).
if (( DRY_RUN )); then
    echo "+ cat /proc/sys/net/ipv4/ip_forward > $STATE_FILE   # valor previo de ip_forward"
elif [[ -f $STATE_FILE ]]; then
    echo "# $STATE_FILE ya existe; se conserva el valor original de ip_forward"
else
    write_file "$STATE_FILE" "ip_forward=$(cat /proc/sys/net/ipv4/ip_forward)"
fi

# 2. Liberar la interfaz de NetworkManager.
if (( DRY_RUN )) || command -v nmcli >/dev/null; then
    run nmcli device set "$AP" managed no
else
    warn "nmcli no está instalado; se omite (asegúrate de que nada más gestione $AP)"
fi

# 3. Bridge LAN con su IP.
run ip link add name "$BRIDGE" type bridge
run ip addr add "$LAN_ADDR" dev "$BRIDGE"
run ip link set "$BRIDGE" up

# 4. hostapd (añade $AP al bridge por sí mismo gracias a bridge=).
write_file "$HOSTAPD_CONF" "$(hostapd_conf "$PASSPHRASE")" "$(hostapd_conf '********')"
run hostapd -B -P "$RUN_DIR/hostapd.pid" "$HOSTAPD_CONF"

# 4b. Desactivar offloads de la NIC. Con GRO/LRO/GSO/TSO activos, la captura
# (libpcap) en br-nids ve "superpaquetes" de hasta 64 KB, mientras que en
# CIC-IDS2017 ningún paquete pasa de la MTU: las features de tamaño de paquete
# no se parecerían a las del entrenamiento. net-down.sh restaura WAN y AP.
set_offloads "$WAN" "${UPLINK_OFFLOADS[@]}"
set_offloads "$AP" "${UPLINK_OFFLOADS[@]}"
set_offloads "$BRIDGE" "${BRIDGE_OFFLOADS[@]}"

# 5. dnsmasq: DHCP y DNS solo en el bridge.
write_file "$DNSMASQ_CONF" "$DNSMASQ_CONTENT"
run dnsmasq --conf-file="$DNSMASQ_CONF" --pid-file="$RUN_DIR/dnsmasq.pid"

# 6. Reenvío IPv4.
run sysctl -w net.ipv4.ip_forward=1

# 7. NAT y reenvío en la tabla propia inet nids.
write_file "$NFT_FILE" "$NFT_CONTENT"
run nft -f "$NFT_FILE"

DONE=1
trap - INT TERM
echo "Listo: AP '$SSID' en $AP, LAN $LAN_ADDR en $BRIDGE, salida por $WAN."
echo "Para deshacerlo: sudo $SCRIPT_DIR/net-down.sh"
