"""Fixtures compartidas: PCAP sintético pequeño generado con scapy."""

import pytest
from scapy.layers.inet import ICMP, IP, TCP
from scapy.layers.l2 import Ether
from scapy.packet import Raw
from scapy.utils import wrpcap

CLIENT = "192.168.50.10"
SERVER = "192.168.50.20"
SCANNER = "192.168.50.66"
SCAN_PORTS = list(range(1000, 1020))  # 20 puertos distintos


def _pkt(src, dst, l4, t):
    p = Ether(src="02:00:00:00:00:01", dst="02:00:00:00:00:02") / IP(src=src, dst=dst) / l4
    p.time = t
    return p


def build_tiny_packets():
    """Conexión TCP completa + barrido SYN a 20 puertos + un ICMP echo.

    Timestamps crecientes y realistas (empiezan en un epoch fijo).
    Flujos esperados: 1 (TCP) + 20 (SYN) + 1 (ICMP) = 22.
    """
    t = 1_700_000_000.0
    pkts = []
    cport, sport = 40000, 80

    def add(src, dst, l4, dt=0.01):
        nonlocal t
        t += dt
        pkts.append(_pkt(src, dst, l4, t))

    # Conexión TCP completa: handshake, datos, cierre FIN.
    add(CLIENT, SERVER, TCP(sport=cport, dport=sport, flags="S", seq=100))
    add(SERVER, CLIENT, TCP(sport=sport, dport=cport, flags="SA", seq=500, ack=101))
    add(CLIENT, SERVER, TCP(sport=cport, dport=sport, flags="A", seq=101, ack=501))
    add(CLIENT, SERVER, TCP(sport=cport, dport=sport, flags="PA", seq=101, ack=501) / Raw(b"GET / HTTP/1.0\r\n\r\n"))
    add(SERVER, CLIENT, TCP(sport=sport, dport=cport, flags="PA", seq=501, ack=119) / Raw(b"HTTP/1.0 200 OK\r\n\r\nhola"))
    add(CLIENT, SERVER, TCP(sport=cport, dport=sport, flags="FA", seq=119, ack=525))
    add(SERVER, CLIENT, TCP(sport=sport, dport=cport, flags="FA", seq=525, ack=120))
    add(CLIENT, SERVER, TCP(sport=cport, dport=sport, flags="A", seq=120, ack=526))

    # Barrido SYN: un paquete por puerto destino (flujos de un solo paquete).
    for port in SCAN_PORTS:
        add(SCANNER, SERVER, TCP(sport=55555, dport=port, flags="S", seq=1), dt=0.001)

    # ICMP echo suelto.
    add(CLIENT, SERVER, ICMP(type=8, id=1, seq=1) / Raw(b"ping"), dt=0.5)
    return pkts


@pytest.fixture(scope="session")
def tiny_pcap(tmp_path_factory) -> str:
    path = tmp_path_factory.mktemp("pcap") / "tiny.pcap"
    wrpcap(str(path), build_tiny_packets())
    return str(path)


@pytest.fixture(scope="session")
def empty_pcap(tmp_path_factory) -> str:
    path = tmp_path_factory.mktemp("pcap") / "empty.pcap"
    wrpcap(str(path), [])
    return str(path)
