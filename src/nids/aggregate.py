"""Agregación de alertas por flujo en alertas de ataque.

Un flujo sospechoso suelto no es un ataque: un móvil normal produce unos pocos
por minuto, mientras que un barrido o una denegación de servicio producen
cientos. Una alerta agregada significa "al menos `min_flows` flujos de la misma
clase desde el mismo origen (o hacia el mismo destino desde al menos
`min_sources_dst` orígenes distintos) en `window_s` segundos".

El tiempo es el del flujo (`alert["ts"]`), nunca el reloj del sistema, así que
reproducir un PCAP da el mismo resultado que capturarlo. "Ahora" es el mayor
`ts` visto: nfstream emite los flujos al expirar, de modo que llegan algo
desordenados. Un flujo atrasado cuenta si cae dentro de la ventana actual de su
clave; uno más antiguo que la ventana se ignora.
"""

from __future__ import annotations

from collections.abc import Iterable
from datetime import datetime

ORIGIN = "origen"
DEST = "destino"
MAX_PORTS = 10
SWEEP_INTERVAL_MS = 1000  # barrido global de claves como mucho una vez por segundo de flujo


def _ts_ms(ts: str) -> int:
    """ISO 8601 (con sufijo Z) -> milisegundos desde epoch."""
    return round(datetime.fromisoformat(ts).timestamp() * 1000)


class AlertAggregator:
    """Agrupa alertas por flujo y emite una alerta agregada por ataque.

    Claves: (`origen`, src_ip, label) y (`destino`, dst_ip, label). La de
    destino solo dispara con al menos `min_sources_dst` src_ip distintos. Al
    disparar una clave se emite la alerta, se vacía su ventana y la clave queda
    en enfriamiento hasta `ts + window_s` (los flujos que llegan entretanto se
    descartan para esa clave). Cuando dispara la clave de origen, sus flujos se
    quitan también de las ventanas de destino, para que un único atacante no
    produzca dos alertas agregadas.
    """

    def __init__(self, window_s: float = 60.0, min_flows: int = 30, min_sources_dst: int = 3):
        if not window_s > 0:
            raise ValueError("window_s debe ser > 0")
        if min_flows < 1:
            raise ValueError("min_flows debe ser >= 1")
        if min_sources_dst < 1:
            raise ValueError("min_sources_dst debe ser >= 1")
        self.window_s = window_s
        self.min_flows = int(min_flows)
        self.min_sources_dst = int(min_sources_dst)
        self._window_ms = window_s * 1000
        self._now: int | None = None
        self._next_id = 0
        self._last_sweep: int | None = None
        # clave -> {id de flujo: (ts_ms, alerta)}; dict para quitar por identidad.
        self._windows: dict[tuple, dict[int, tuple[int, dict]]] = {}
        self._cooldown: dict[tuple, int] = {}  # clave -> fin del enfriamiento (ms)

    def n_keys(self) -> int:
        """Número de claves con estado (ventana o enfriamiento)."""
        return len(self._windows.keys() | self._cooldown.keys())

    def add(self, alert: dict) -> list[dict]:
        """Añade una alerta por flujo y devuelve las alertas agregadas que dispara."""
        ts = _ts_ms(alert["ts"])
        self._now = ts if self._now is None else max(self._now, ts)
        fid = self._next_id
        self._next_id += 1
        self._maybe_sweep()
        if ts < self._now - self._window_ms:
            return []  # más antiguo que cualquier ventana: no cuenta

        label = alert["label"]
        k_src = (ORIGIN, alert["src_ip"], label)
        k_dst = (DEST, alert["dst_ip"], label)
        out: list[dict] = []

        if self._accept(k_src):
            win = self._windows.setdefault(k_src, {})
            win[fid] = (ts, alert)
            if len(win) >= self.min_flows:
                out.append(self._fire(k_src, alert, ts))
                # Los flujos de ese origen ya están en su alerta: fuera de los destinos.
                fired = self._windows.pop(k_src)
                for other_id, (_, a) in fired.items():
                    dw = self._windows.get((DEST, a["dst_ip"], label))
                    if dw is not None:
                        dw.pop(other_id, None)
                        if not dw:
                            del self._windows[(DEST, a["dst_ip"], label)]
                return out  # el flujo que dispara el origen no cuenta para el destino

        if self._accept(k_dst):
            win = self._windows.setdefault(k_dst, {})
            win[fid] = (ts, alert)
            if len(win) >= self.min_flows:
                sources = {a["src_ip"] for _, a in win.values()}
                if len(sources) >= self.min_sources_dst:
                    out.append(self._fire(k_dst, alert, ts))
                    del self._windows[k_dst]
        return out

    def _accept(self, key: tuple) -> bool:
        """Poda la ventana de `key` y dice si la clave admite flujos (sin enfriamiento)."""
        until = self._cooldown.get(key)
        if until is not None:
            if self._now < until:
                return False
            del self._cooldown[key]
        win = self._windows.get(key)
        if win:
            self._prune(key, win)
        return True

    def _prune(self, key: tuple, win: dict[int, tuple[int, dict]]) -> None:
        limit = self._now - self._window_ms
        old = [i for i, (t, _) in win.items() if t < limit]
        for i in old:
            del win[i]
        if not win:
            del self._windows[key]

    def _maybe_sweep(self) -> None:
        """Poda todas las claves y borra las vacías o con el enfriamiento vencido."""
        if self._last_sweep is not None and self._now - self._last_sweep < SWEEP_INTERVAL_MS:
            return
        self._last_sweep = self._now
        for key, win in list(self._windows.items()):
            self._prune(key, win)
        for key, until in list(self._cooldown.items()):
            if self._now >= until:
                del self._cooldown[key]

    def _fire(self, key: tuple, trigger: dict, ts: int) -> dict:
        role, ip, label = key
        entries = sorted(self._windows[key].values(), key=lambda e: e[0])
        alerts = [a for _, a in entries]
        other = "dst_ip" if role == ORIGIN else "src_ip"
        self._cooldown[key] = ts + self._window_ms
        return {
            "ts": trigger["ts"],
            "type": "agregada",
            "label": label,
            "role": role,
            "ip": ip,
            "flows": len(alerts),
            "confidence": round(sum(float(a["confidence"]) for a in alerts) / len(alerts), 4),
            "first_ts": alerts[0]["ts"],
            "last_ts": alerts[-1]["ts"],
            "dst_ports": sorted({int(a["dst_port"]) for a in alerts})[:MAX_PORTS],
            "peers": len({a[other] for a in alerts}),
        }


def replay_aggregation(
    alerts: Iterable[dict], window_s: float = 60.0, min_flows: int = 30, min_sources_dst: int = 3
) -> list[dict]:
    """Pasa `alerts` en orden por un agregador nuevo y devuelve lo que emite.

    Función pura (sin estado compartido), pensada para calibrar los parámetros
    con alertas por flujo ya guardadas.
    """
    agg = AlertAggregator(window_s, min_flows, min_sources_dst)
    out: list[dict] = []
    for a in alerts:
        out.extend(agg.add(a))
    return out
