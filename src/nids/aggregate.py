"""Agregación de alertas por flujo en alertas de ataque.

Un flujo sospechoso suelto no es un ataque: un móvil normal produce unos pocos
por minuto, mientras que un barrido o una denegación de servicio producen
cientos. Una alerta agregada significa "al menos `min_flows` flujos de la misma
clase desde el mismo origen (o hacia el mismo destino desde al menos
`min_sources_dst` orígenes distintos) en `window_s` segundos".

El tiempo es el del flujo (`alert["ts"]`), nunca el reloj del sistema, así que
reproducir un PCAP da el mismo resultado que capturarlo. nfstream emite los
flujos al expirar (varios procesos medidores, expiración perezosa), así que
llegan desordenados, a veces más de un minuto. Por eso cada clave tiene su
propio reloj: su "ahora" es el mayor `ts` de los flujos que han entrado en
ella. Un flujo atrasado cuenta si cae dentro de la ventana de su clave según ese
reloj; la actividad de otros equipos o clases nunca hace que se descarte.

El "ahora" global (mayor `ts` visto) solo sirve para liberar memoria: una clave
cuyo flujo más nuevo es anterior a "ahora" − (ventana de su clase +
`LATE_MARGIN_S`) se borra en el barrido periódico.

Cada clase puede tener su propia ventana y umbral (`per_class`): hydra genera
unos 13 flujos FuerzaBruta por minuto y nunca llegaría a 20 en 60 s, así que
por defecto FuerzaBruta usa 120 s y 10 flujos.

Identificadores: cada alerta agregada lleva `alert_id` (UUID versión 4 por
defecto) y `flow_ids`, los `flow_id` de los flujos de su ventana. Los flujos
que llegan después y caen en el enfriamiento de la alerta quedan enlazados a
ella por `add_linked`, que devuelve su `alert_id`. Así un backend puede unir
exactamente una alerta agregada con todos sus flujos.

La fuerza bruta es "muchos intentos contra el mismo objetivo": para las clases
de `same_target_classes` (por defecto FuerzaBruta) la clave de origen incluye
también el destino. Así el tráfico HTTPS normal de un móvil, repartido entre
muchos servidores, no suma, mientras que hydra (todo contra un equipo) sí.
"""

from __future__ import annotations

import heapq
import math
import uuid
from collections.abc import Callable, Iterable
from datetime import datetime

from nids.config import CLASSES

ORIGIN = "origen"
DEST = "destino"
MAX_PORTS = 10
SWEEP_INTERVAL_MS = 1000  # barrido global de claves como mucho una vez por segundo de flujo
LATE_MARGIN_S = 300  # margen para flujos tardíos antes de liberar una clave inactiva
LATE_MARGIN_MS = LATE_MARGIN_S * 1000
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
    `now`/`now_iso` es el reloj de la clave: el mayor `ts` de los flujos que
    han entrado (no baja aunque esos flujos se quiten después).
    """

    __slots__ = ("entries", "heap", "per_src", "capped", "cap", "now", "now_iso")

    def __init__(self, cap: int | None = None):
        self.entries: dict[int, tuple[int, dict]] = {}
        self.heap: list[tuple[int, int]] = []
        self.cap = cap
        self.per_src: dict[str, int] = {}
        self.capped = 0
        self.now: int | None = None
        self.now_iso = ""

    def add(self, fid: int, ts: int, alert: dict) -> None:
        if self.now is None or ts > self.now:
            self.now, self.now_iso = ts, alert["ts"]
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
    enfriamiento hasta el reloj de la clave + `window_s`. Un flujo cuyo propio
    `ts` es anterior a ese fin se descarta para esa clave, llegue cuando llegue
    (lo cubre la alerta ya emitida); uno con `ts` posterior empieza una
    ventana nueva.

    Cada clave decide con su propio reloj: un flujo más antiguo que el reloj de
    la clave − ventana no entra en esa clave, pero puede entrar en la otra
    (origen o destino) si cae dentro de la ventana de ésta.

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

    `id_factory` crea el `alert_id` de cada alerta disparada; por defecto
    `str(uuid.uuid4())`. Los tests pasan uno determinista.
    """

    def __init__(
        self,
        window_s: float = 60.0,
        min_flows: int = 20,
        min_sources_dst: int = 3,
        per_class: dict[str, tuple[float, int]] | None = None,
        same_target_classes: Iterable[str] | None = None,
        id_factory: Callable[[], str] = lambda: str(uuid.uuid4()),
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
        self._now: int | None = None  # "ahora" global: solo para liberar memoria
        self._next_id = 0
        self._last_sweep: int | None = None
        self._windows: dict[tuple, _Window] = {}
        self._cooldown: dict[tuple, float] = {}  # clave -> fin del enfriamiento (ms)
        self._cooldown_ids: dict[tuple, str] = {}  # clave -> alert_id de su enfriamiento
        self._id_factory = id_factory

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
        return self.add_linked(alert)[0]

    def add_linked(self, alert: dict) -> tuple[list[dict], str | None]:
        """Como `add`, y además devuelve el `alert_id` que cubre este flujo.

        Es el de la alerta que dispara el flujo, o el de la alerta cuya clave
        (de origen o de destino, la que bloqueó el flujo) está en
        enfriamiento. `None` si el flujo no queda cubierto por ninguna alerta
        (todavía): si luego entra en una alerta, aparece en sus `flow_ids`.
        """
        ts = _ts_ms(alert["ts"])
        if self._now is None or ts > self._now:
            self._now = ts
        fid = self._next_id
        self._next_id += 1
        self._maybe_sweep()
        label = alert["label"]
        window_ms, min_flows, src_cap = self._settings(label)

        k_src = self._origin_key(alert, label)
        k_dst = (DEST, alert["dst_ip"], label)

        if self._in_cooldown(k_src, ts):
            # Origen en enfriamiento: el flujo tampoco cuenta para el destino.
            return [], self._cooldown_ids[k_src]
        win = self._admit(k_src, ts, window_ms, None)
        if win is not None:
            win.add(fid, ts, alert)
            win.prune(win.now - window_ms)
            if len(win.entries) >= min_flows:
                fired, entries = self._fire(k_src)
                # Los flujos de ese origen ya están en su alerta: fuera de los destinos.
                self._remove_elsewhere(entries, DEST, label)
                return [fired], fired["alert_id"]  # el flujo que dispara no cuenta para el destino

        if self._in_cooldown(k_dst, ts):
            return [], self._cooldown_ids[k_dst]
        win = self._admit(k_dst, ts, window_ms, src_cap)
        if win is None:
            return [], None
        win.add(fid, ts, alert)
        win.prune(win.now - window_ms)
        if win.capped >= min_flows and len(win.per_src) >= self.min_sources_dst:
            fired, entries = self._fire(k_dst)
            self._remove_elsewhere(entries, ORIGIN, label)
            return [fired], fired["alert_id"]
        return [], None

    def _remove_elsewhere(
        self, entries: dict[int, tuple[int, dict]], role: str, label: str
    ) -> None:
        """Quita por id los flujos de una alerta disparada de las ventanas del otro rol."""
        for fid, (_, a) in entries.items():
            key = self._origin_key(a, label) if role == ORIGIN else (DEST, a["dst_ip"], label)
            w = self._windows.get(key)
            if w is not None:
                # La ventana puede quedar vacía; se conserva para no perder el
                # reloj de la clave (el barrido la libera).
                w.remove(fid)

    def _in_cooldown(self, key: tuple, ts: int) -> bool:
        """¿Cae el `ts` del flujo antes del fin del enfriamiento de `key`?

        El enfriamiento no se borra al vencer aquí: un flujo tardío con `ts`
        anterior al fin sigue cubierto por la alerta. Lo libera el barrido.
        """
        until = self._cooldown.get(key)
        return until is not None and ts < until

    def _admit(self, key: tuple, ts: int, window_ms: float, cap: int | None) -> _Window | None:
        """Ventana de `key` donde debe entrar el flujo, o None si es demasiado viejo.

        "Demasiado viejo" según el reloj de la propia clave: ts < reloj − ventana.
        """
        win = self._windows.get(key)
        if win is None:
            win = self._windows[key] = _Window(cap=cap)
        elif win.now is not None and ts < win.now - window_ms:
            return None
        return win

    def _maybe_sweep(self) -> None:
        """Libera claves inactivas y enfriamientos vencidos según el "ahora" global.

        Una clave se borra si su flujo más nuevo es anterior a "ahora" −
        (ventana de su clase + `LATE_MARGIN_S`); un enfriamiento, si terminó
        antes de "ahora" − `LATE_MARGIN_S`. El margen deja sitio a flujos
        tardíos; las ventanas ya se podan con su propio reloj al añadir.
        """
        if self._last_sweep is not None and self._now - self._last_sweep < SWEEP_INTERVAL_MS:
            return
        self._last_sweep = self._now
        for key, win in list(self._windows.items()):
            limit = self._now - self._settings(_label(key))[0] - LATE_MARGIN_MS
            if win.now is None or win.now < limit:
                del self._windows[key]
        limit = self._now - LATE_MARGIN_MS
        for key, until in list(self._cooldown.items()):
            if until < limit:
                del self._cooldown[key]
                self._cooldown_ids.pop(key, None)

    def _fire(self, key: tuple) -> tuple[dict, dict[int, tuple[int, dict]]]:
        """Saca la ventana de `key`, la pone en enfriamiento; devuelve (alerta, flujos).

        La alerta lleva un `alert_id` nuevo, que se guarda con el enfriamiento,
        y `flow_ids` en orden de `ts` (se saltan los flujos sin `flow_id`).
        """
        role, ip, label = key[0], key[1], _label(key)
        win = self._windows.pop(key)
        alerts = [a for _, a in sorted(win.entries.values(), key=lambda e: e[0])]
        other = "dst_ip" if role == ORIGIN else "src_ip"
        alert_id = self._id_factory()
        # Reloj de la clave (mayor ts que ha entrado): la alerta nunca es
        # anterior a su último flujo.
        self._cooldown[key] = win.now + self._settings(label)[0]
        self._cooldown_ids[key] = alert_id
        alert = {
            "alert_id": alert_id,
            "ts": win.now_iso,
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
            "flow_ids": [a["flow_id"] for a in alerts if a.get("flow_id") is not None],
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
