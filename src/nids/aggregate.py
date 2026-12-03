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

Cada clase puede tener su propia ventana y umbral (`per_class`): hydra genera
unos 13 flujos FuerzaBruta por minuto y nunca llegaría a 20 en 60 s, así que
por defecto FuerzaBruta usa 120 s y 10 flujos.

La fuerza bruta es "muchos intentos contra el mismo objetivo": para las clases
de `same_target_classes` (por defecto FuerzaBruta) la clave de origen incluye
también el destino. Así el tráfico HTTPS normal de un móvil, repartido entre
muchos servidores, no suma, mientras que hydra (todo contra un equipo) sí.
"""

from __future__ import annotations

import heapq
import math
from collections.abc import Iterable
from datetime import datetime

from nids.config import CLASSES

ORIGIN = "origen"
DEST = "destino"
MAX_PORTS = 10
SWEEP_INTERVAL_MS = 1000  # barrido global de claves como mucho una vez por segundo de flujo
DEFAULT_PER_CLASS: dict[str, tuple[float, int]] = {"FuerzaBruta": (120.0, 10)}
DEFAULT_SAME_TARGET: frozenset[str] = frozenset({"FuerzaBruta"})


def _label(key: tuple) -> str:
    """Etiqueta de una clave: siempre el último elemento (claves de 3 o 4 campos)."""
    return key[-1]


def _ts_ms(ts: str) -> int:
    """ISO 8601 (con sufijo Z) -> milisegundos desde epoch."""
    return round(datetime.fromisoformat(ts).timestamp() * 1000)


class _Window:
    """Flujos de una clave en la ventana actual.

    `entries` permite quitar flujos por identidad; `heap` (ts, id) permite podar
    los caducados sin recorrer la ventana entera (borrado perezoso: un id que ya
    no está en `entries` se salta). En las claves de destino, `per_src` cuenta
    flujos por origen y `capped` es la suma de esos conteos con tope `cap`.
    """

    __slots__ = ("entries", "heap", "per_src", "capped", "cap")

    def __init__(self, cap: int | None = None):
        self.entries: dict[int, tuple[int, dict]] = {}
        self.heap: list[tuple[int, int]] = []
        self.cap = cap
        self.per_src: dict[str, int] = {}
        self.capped = 0

    def add(self, fid: int, ts: int, alert: dict) -> None:
        self.entries[fid] = (ts, alert)
        heapq.heappush(self.heap, (ts, fid))
        if self.cap is not None:
            src = alert["src_ip"]
            n = self.per_src.get(src, 0)
            if n < self.cap:
                self.capped += 1
            self.per_src[src] = n + 1

    def remove(self, fid: int) -> None:
        entry = self.entries.pop(fid, None)
        if entry is None or self.cap is None:
            return
        src = entry[1]["src_ip"]
        n = self.per_src[src]
        if n <= self.cap:
            self.capped -= 1
        if n == 1:
            del self.per_src[src]
        else:
            self.per_src[src] = n - 1

    def prune(self, limit: int) -> None:
        heap = self.heap
        while heap and heap[0][0] < limit:
            _, fid = heapq.heappop(heap)
            self.remove(fid)  # no hace nada si ya se quitó


class AlertAggregator:
    """Agrupa alertas por flujo y emite una alerta agregada por ataque.

    Claves: (`origen`, src_ip, label) y (`destino`, dst_ip, label); para las
    clases de `same_target_classes` la de origen es (`origen`, src_ip, dst_ip,
    label) y su alerta lleva además `target` = dst_ip. Al disparar
    una clave se emite la alerta, se vacía su ventana y la clave queda en
    enfriamiento `window_s` segundos desde "ahora" (los flujos que llegan
    entretanto se descartan para esa clave).

    Para que un ataque dé una sola alerta:
    - Al disparar el origen, sus flujos salen de las ventanas de destino; y
      mientras el origen está en enfriamiento, sus flujos no entran en ningún
      destino (ya están cubiertos por su alerta).
    - Al disparar el destino, sus flujos salen de las ventanas de origen.
    - La regla de destino es para ataques repartidos (DDoS): necesita
      `min_sources_dst` orígenes distintos y cuenta como mucho
      ceil(min_flows / min_sources_dst) flujos por origen. Así un atacante con
      casi `min_flows` flujos más dos falsos positivos sueltos no dispara el
      destino antes que su propio origen.

    `per_class[label] = (window_s, min_flows)` sustituye, para esa clase, la
    ventana, el umbral, el tope por origen de la regla de destino y el
    enfriamiento. `None` usa `DEFAULT_PER_CLASS`; `{}` desactiva los ajustes.

    `same_target_classes`: `None` usa `DEFAULT_SAME_TARGET`; un conjunto vacío
    vuelve a la clave de origen sin destino para todas las clases.
    """

    def __init__(
        self,
        window_s: float = 60.0,
        min_flows: int = 20,
        min_sources_dst: int = 3,
        per_class: dict[str, tuple[float, int]] | None = None,
        same_target_classes: Iterable[str] | None = None,
    ):
        if min_sources_dst < 1:
            raise ValueError("min_sources_dst debe ser >= 1")
        self.window_s = window_s
        self.min_flows = int(min_flows)
        self.min_sources_dst = int(min_sources_dst)
        self._default = self._params(window_s, min_flows)
        if per_class is None:
            per_class = DEFAULT_PER_CLASS
        self.per_class: dict[str, tuple[float, int]] = {}
        self._class_params: dict[str, tuple[float, int, int]] = {}
        for label, value in per_class.items():
            if label not in CLASSES:
                raise ValueError(f"clase desconocida en per_class: {label!r}")
            try:
                w, n = value
            except (TypeError, ValueError):
                raise ValueError(f"per_class[{label!r}] debe ser (window_s, min_flows)") from None
            self._class_params[label] = self._params(w, n)
            self.per_class[label] = (float(w), int(n))
        if same_target_classes is None:
            same_target_classes = DEFAULT_SAME_TARGET
        same = frozenset(same_target_classes)
        unknown = sorted(same - set(CLASSES))
        if unknown:
            raise ValueError(f"clase desconocida en same_target_classes: {unknown!r}")
        self.same_target_classes = same
        self._now: int | None = None
        self._now_iso = ""
        self._next_id = 0
        self._last_sweep: int | None = None
        self._windows: dict[tuple, _Window] = {}
        self._cooldown: dict[tuple, float] = {}  # clave -> fin del enfriamiento (ms)

    def _params(self, window_s: float, min_flows: int) -> tuple[float, int, int]:
        """Valida y devuelve (ventana en ms, min_flows, tope por origen)."""
        if not window_s > 0:
            raise ValueError("window_s debe ser > 0")
        if min_flows < 1 or int(min_flows) != min_flows:
            raise ValueError("min_flows debe ser un entero >= 1")
        n = int(min_flows)
        return float(window_s) * 1000, n, math.ceil(n / self.min_sources_dst)

    def _settings(self, label: str) -> tuple[float, int, int]:
        """(ventana en ms, min_flows, tope por origen) de la clase `label`."""
        return self._class_params.get(label, self._default)

    def _origin_key(self, alert: dict, label: str) -> tuple:
        """Clave de origen del flujo; incluye el destino si la clase lo pide."""
        if label in self.same_target_classes:
            return (ORIGIN, alert["src_ip"], alert["dst_ip"], label)
        return (ORIGIN, alert["src_ip"], label)

    def window_s_for(self, label: str) -> float:
        """Ventana (s) que usa la clase `label`; sirve para mostrarla en consola."""
        return self._settings(label)[0] / 1000

    def n_keys(self) -> int:
        """Número de claves con estado (ventana o enfriamiento)."""
        return len(self._windows.keys() | self._cooldown.keys())

    def add(self, alert: dict) -> list[dict]:
        """Añade una alerta por flujo y devuelve las alertas agregadas que dispara."""
        ts = _ts_ms(alert["ts"])
        if self._now is None or ts > self._now:
            self._now, self._now_iso = ts, alert["ts"]
        fid = self._next_id
        self._next_id += 1
        self._maybe_sweep()
        label = alert["label"]
        window_ms, min_flows, src_cap = self._settings(label)
        if ts < self._now - window_ms:
            return []  # más antiguo que la ventana de su clase: no cuenta

        k_src = self._origin_key(alert, label)
        k_dst = (DEST, alert["dst_ip"], label)

        if not self._accept(k_src):
            return []  # origen en enfriamiento: el flujo tampoco cuenta para el destino
        win = self._windows.get(k_src)
        if win is None:
            win = self._windows[k_src] = _Window()
        win.add(fid, ts, alert)
        if len(win.entries) >= min_flows:
            fired, entries = self._fire(k_src)
            # Los flujos de ese origen ya están en su alerta: fuera de los destinos.
            self._remove_elsewhere(entries, DEST, label)
            return [fired]  # el flujo que dispara no cuenta para el destino

        if not self._accept(k_dst):
            return []
        win = self._windows.get(k_dst)
        if win is None:
            win = self._windows[k_dst] = _Window(cap=src_cap)
        win.add(fid, ts, alert)
        if win.capped >= min_flows and len(win.per_src) >= self.min_sources_dst:
            fired, entries = self._fire(k_dst)
            self._remove_elsewhere(entries, ORIGIN, label)
            return [fired]
        return []

    def _remove_elsewhere(
        self, entries: dict[int, tuple[int, dict]], role: str, label: str
    ) -> None:
        """Quita por id los flujos de una alerta disparada de las ventanas del otro rol."""
        for fid, (_, a) in entries.items():
            key = self._origin_key(a, label) if role == ORIGIN else (DEST, a["dst_ip"], label)
            w = self._windows.get(key)
            if w is not None:
                w.remove(fid)
                if not w.entries:
                    del self._windows[key]

    def _accept(self, key: tuple) -> bool:
        """Poda la ventana de `key` y dice si la clave admite flujos (sin enfriamiento)."""
        until = self._cooldown.get(key)
        if until is not None:
            if self._now < until:
                return False
            del self._cooldown[key]
        win = self._windows.get(key)
        if win is not None:
            self._prune(key, win)
        return True

    def _prune(self, key: tuple, win: _Window) -> None:
        # Cada clave se poda con la ventana de su clase: una clase de ventana
        # larga no pierde flujos por el barrido global.
        win.prune(self._now - self._settings(_label(key))[0])
        if not win.entries:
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

    def _fire(self, key: tuple) -> tuple[dict, dict[int, tuple[int, dict]]]:
        """Saca la ventana de `key`, la pone en enfriamiento; devuelve (alerta, flujos)."""
        role, ip, label = key[0], key[1], _label(key)
        win = self._windows.pop(key)
        alerts = [a for _, a in sorted(win.entries.values(), key=lambda e: e[0])]
        other = "dst_ip" if role == ORIGIN else "src_ip"
        # "Ahora" (mayor ts visto): la alerta nunca es anterior a su último flujo.
        self._cooldown[key] = self._now + self._settings(label)[0]
        alert = {
            "ts": self._now_iso,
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
        if len(key) == 4:
            alert["target"] = key[2]  # clave (origen, src_ip, dst_ip, label)
        return alert, win.entries


def replay_aggregation(
    alerts: Iterable[dict],
    window_s: float = 60.0,
    min_flows: int = 20,
    min_sources_dst: int = 3,
    per_class: dict[str, tuple[float, int]] | None = None,
    same_target_classes: Iterable[str] | None = None,
) -> list[dict]:
    """Pasa `alerts` en orden por un agregador nuevo y devuelve lo que emite.

    Función pura (sin estado compartido), pensada para calibrar los parámetros
    con alertas por flujo ya guardadas.
    """
    agg = AlertAggregator(window_s, min_flows, min_sources_dst, per_class, same_target_classes)
    out: list[dict] = []
    for a in alerts:
        out.extend(agg.add(a))
    return out
