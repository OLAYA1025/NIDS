"""Catálogo inventado de `nids.fakedata`: dispositivos, dominios y parámetros.

Todo lo de este fichero es inventado o de conocimiento público:

- Las MACs usan OUIs públicos de fabricantes reales (registro de la IEEE) con
  la parte final inventada; los atacantes y el router usan MACs con el bit de
  administración local, como las interfaces virtuales del laboratorio.
- Las IPs de los dominios son direcciones públicas representativas de cada
  empresa, de conocimiento público. Ninguna sale de las grabaciones del usuario.
- Los parámetros numéricos marcados como "calibrado con una grabación local no
  versionada" son agregados (medianas, percentiles, proporciones) medidos en
  local sobre una navegación de móvil y una sesión de ataques del laboratorio.
  Ningún fichero derivado de esas grabaciones está en el repositorio.
"""

from __future__ import annotations

from typing import NamedTuple


class FakeDevice(NamedTuple):
    name: str
    hostname: str | None
    mac: str
    ip: str
    kind: str  # movil, tablet, portatil, tv, camara, consola, atacante


class FakeDomain(NamedTuple):
    name: str
    ips: tuple[str, ...]  # vacío: el nombre no existe (respuesta nxdomain)
    weight: float


class FakeMulticast(NamedTuple):
    ip: str
    mac: str
    port: int
    protocol: int


GATEWAY_IP = "192.168.50.1"
GATEWAY_MAC = "02:4e:49:44:53:01"

DEVICES: tuple[FakeDevice, ...] = (
    FakeDevice("movil-samsung", "Galaxy-A54", "00:16:32:4a:7e:15", "192.168.50.50", "movil"),
    # MAC aleatoria (bit de administración local): sin fabricante.
    FakeDevice("iphone", "iPhone", "7a:3f:c2:91:0d:44", "192.168.50.51", "movil"),
    FakeDevice("portatil", "lenovo-ideapad", "48:c3:5a:9b:21:07", "192.168.50.52", "portatil"),
    FakeDevice("tele", "LGwebOSTV", "ac:5a:f0:63:18:c2", "192.168.50.53", "tv"),
    FakeDevice("camara", None, "50:c7:bf:2d:84:9e", "192.168.50.54", "camara"),
    FakeDevice("consola", "PS5-312", "00:1d:0d:b7:5c:30", "192.168.50.55", "consola"),
    FakeDevice("movil-xiaomi", "Redmi-Note-12", "cc:eb:5e:18:a2:6f", "192.168.50.56", "movil"),
    FakeDevice("ipad", "iPad", "f0:99:b6:3e:57:d1", "192.168.50.57", "tablet"),
)
LEAVING = "movil-xiaomi"  # se va a mitad del periodo (baja)
ARRIVING = "ipad"  # llega a mitad del periodo (alta)
FALSE_ALARM_DEVICE = "movil-samsung"

# Atacantes del namespace del laboratorio (IP fija, sin DHCP).
ATTACKERS: tuple[FakeDevice, ...] = tuple(
    FakeDevice(f"atacante-{i - 199}", None, f"02:4e:49:44:53:{i:02x}", f"192.168.50.{i}", "atacante")
    for i in range(200, 204)
)

MULTICAST: tuple[FakeMulticast, ...] = (
    FakeMulticast("224.0.0.251", "01:00:5e:00:00:fb", 5353, 17),  # mDNS
    FakeMulticast("239.255.255.250", "01:00:5e:7f:ff:fa", 1900, 17),  # SSDP
    FakeMulticast("224.0.0.22", "01:00:5e:00:00:16", 0, 2),  # IGMP
)

DOMAINS: tuple[FakeDomain, ...] = (
    FakeDomain("www.google.com", ("142.250.78.4", "142.250.78.36"), 10),
    FakeDomain("www.youtube.com", ("142.250.78.14", "142.250.78.46"), 8),
    FakeDomain("i.ytimg.com", ("142.250.78.22",), 4),
    FakeDomain("connectivitycheck.gstatic.com", ("142.250.78.3",), 2),
    FakeDomain("mtalk.google.com", ("142.250.0.188",), 2),
    FakeDomain("time.google.com", ("216.239.35.0", "216.239.35.4"), 1),
    FakeDomain("dl.google.com", ("142.250.78.142",), 1),
    FakeDomain("www.facebook.com", ("157.240.6.35",), 5),
    FakeDomain("www.instagram.com", ("157.240.6.174",), 6),
    FakeDomain("g.whatsapp.net", ("157.240.6.53",), 4),
    FakeDomain("www.netflix.com", ("54.155.178.5", "3.251.50.149"), 2),
    FakeDomain("nflxvideo.net", ("45.57.40.1", "45.57.41.1"), 3),
    FakeDomain("es.wikipedia.org", ("208.80.154.224",), 2),
    FakeDomain("github.com", ("140.82.112.3", "140.82.113.3"), 2),
    FakeDomain("www.cloudflare.com", ("104.16.123.96", "104.16.124.96"), 1),
    FakeDomain("time.cloudflare.com", ("162.159.200.1", "162.159.200.123"), 1),
    FakeDomain("www.apple.com", ("17.253.144.10",), 2),
    FakeDomain("gateway.icloud.com", ("17.248.160.70",), 3),
    FakeDomain("www.microsoft.com", ("20.112.52.29", "20.81.111.85"), 1),
    FakeDomain("outlook.office365.com", ("52.96.165.18", "52.96.88.146"), 2),
    FakeDomain("open.spotify.com", ("35.186.224.25",), 3),
    FakeDomain("www.amazon.com", ("54.239.28.85",), 2),
    FakeDomain("s3.amazonaws.com", ("52.217.12.30",), 2),
    FakeDomain("discord.com", ("162.159.128.233", "162.159.135.232"), 2),
    FakeDomain("www.twitch.tv", ("151.101.66.167",), 2),
    FakeDomain("www.reddit.com", ("151.101.1.140",), 2),
    FakeDomain("wpad.lan", (), 0.5),  # búsqueda automática de proxy: no existe
)

# Servicio de cada dominio: (protocolo, puerto). Por defecto HTTPS (TCP 443).
SERVICE: dict[str, tuple[int, int]] = {
    "connectivitycheck.gstatic.com": (6, 80),
    "mtalk.google.com": (6, 5228),
    "g.whatsapp.net": (6, 5222),
    "time.google.com": (17, 123),
    "time.cloudflare.com": (17, 123),
}
# Dominios que también van por QUIC (UDP 443).
QUIC = frozenset({"www.google.com", "www.youtube.com", "i.ytimg.com", "www.facebook.com",
                  "www.instagram.com", "dl.google.com", "www.cloudflare.com", "discord.com"})
QUIC_SHARE = 0.45  # parte UDP de esos dominios: ~47 % de UDP en total con el DNS

_PHONE = ("www.google.com", "www.youtube.com", "i.ytimg.com", "connectivitycheck.gstatic.com",
          "mtalk.google.com", "www.facebook.com", "www.instagram.com", "g.whatsapp.net",
          "open.spotify.com", "es.wikipedia.org", "www.reddit.com", "www.twitch.tv",
          "www.amazon.com", "time.google.com", "discord.com", "www.apple.com",
          "gateway.icloud.com")
KIND_DOMAINS: dict[str, tuple[str, ...]] = {
    "movil": _PHONE,
    "tablet": _PHONE,
    "portatil": ("www.google.com", "www.youtube.com", "i.ytimg.com", "github.com",
                 "es.wikipedia.org", "www.microsoft.com", "outlook.office365.com",
                 "www.cloudflare.com", "time.cloudflare.com", "discord.com", "www.reddit.com",
                 "open.spotify.com", "www.amazon.com", "dl.google.com", "wpad.lan"),
    "tv": ("www.youtube.com", "i.ytimg.com", "www.netflix.com", "nflxvideo.net",
           "time.google.com", "www.amazon.com"),
    "camara": ("s3.amazonaws.com", "time.google.com"),
    "consola": ("www.youtube.com", "www.twitch.tv", "discord.com", "www.netflix.com",
                "time.cloudflare.com"),
}

# Ritmo diario por hora local de Colombia (UTC-5): valle de 01 a 07 y pico de
# tarde (19-21). La cámara no lo sigue: sube clips todo el día.
UTC_OFFSET_H = -5
RHYTHM = (0.30, 0.10, 0.06, 0.05, 0.05, 0.05, 0.08, 0.30, 0.45, 0.50, 0.50, 0.55,
          0.65, 0.60, 0.50, 0.50, 0.55, 0.65, 0.85, 1.00, 1.00, 0.95, 0.75, 0.50)
FLAT_KINDS = frozenset({"camara"})

# --- Calibrado con una grabación local no versionada (navegación de un móvil) ---
PHONE_ACTIVE_FLOWS_PER_MIN = 58  # mediana por minuto con el móvil en uso
PHONE_DNS_PER_MIN = 11  # consultas DNS por minuto con el móvil en uso
FLOW_BYTES_MEDIAN = 380  # bytes por flujo (ambos sentidos)
FLOW_BYTES_P90 = 48_000
FLOW_DURATION_MS_MEDIAN = 100
FLOW_DURATION_MS_P90 = 10_500
PROTO_SHARE = {6: 0.52, 17: 0.47, 1: 0.003, 2: 0.008}  # TCP, UDP, ICMP, IGMP
TOP_PORT_SHARE = {443: 0.59, 53: 0.14, 80: 0.05}
# Flujos por minuto en el pico (ritmo 1.0) de cada tipo. Un móvil no está en uso
# todo el rato: en el pico se toma ~1/6 de PHONE_ACTIVE_FLOWS_PER_MIN, para que
# 7 días con scale=1.0 quepan en 150 MB.
BASE_FPM = {"movil": 9.0, "tablet": 7.0, "portatil": 9.0, "tv": 2.5, "camara": 1.0,
            "consola": 2.0}
MULTICAST_SHARE = 0.025  # mDNS, SSDP, IGMP (fuera de alcance)
ICMP_SHARE = 0.003
LAN_SHARE = 0.01  # móvil -> tele (mando a distancia de la app)
DEVICE_DNS_TTL_S = (300, 900)  # caché del propio dispositivo (~14 % de flujos DNS)
DNSMASQ_TTL_S = 300  # caché de dnsmasq: dentro de ella `cached: true`

# --- Calibrado con una grabación local no versionada (ataques del laboratorio) ---
PORTSCAN_FLOWS = (800, 1000)  # un barrido nmap: 1-2 paquetes por puerto, ~112 B
PORTSCAN_SPAN_S = (1.0, 8.0)
DOS_FLOWS = (300, 500)  # 2 paquetes, ~276 B, a un único puerto de servicio
DOS_SPAN_S = (90.0, 180.0)
FB_FLOWS_PER_MIN = (12.0, 15.0)  # hydra contra SSH: ~42 paquetes, ~6,5 KB, ~18 s por flujo
FB_MINUTES = (3.0, 5.0)
FB_LOWCONF_SHARE = 0.3  # en el laboratorio fue ~0,6; aquí menos para que la alerta salga siempre
DDOS_FLOWS_PER_MIN = (12.0, 16.0)  # por atacante: por debajo del umbral de origen (20/60 s)
DDOS_MINUTES = (3.0, 5.0)
FALSE_ALARM_FLOWS = (21, 24)  # justo por encima del umbral (20 en 60 s)
PHONE_LOWCONF_PER_DAY = (3, 5)
LEASE_TIME_S = 12 * 3600
LEASE_RENEW_S = 6 * 3600
