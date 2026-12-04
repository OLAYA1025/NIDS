"""Pipeline en vivo: nfstream -> cola acotada -> clasificador -> alertas JSONL.

La fuente puede ser una interfaz (captura real) o un PCAP (reproducción); el
código es el mismo en ambos casos porque `iter_flows` acepta los dos.

- Un hilo productor lee flujos con `iter_flows` y los mete en una cola de
  tamaño fijo. Si la cola está llena, el flujo se descarta y se cuenta (la
  captura nunca se bloquea esperando al modelo).
- El hilo principal saca flujos en lotes, descarta los fuera de alcance
  (`in_scope`: IGMP, multicast, broadcast) y clasifica el resto con
  `classify_rows`.
- Los extremos de cada alerta se orientan cliente -> servidor
  (`orient_endpoints`); las features no cambian.
- Cada flujo recibe un `flow_id` (UUID v4) al salir de la cola. Con
  `traffic_path`, todos los flujos (también los fuera de alcance, marcados con
  `in_scope: false`) se escriben en el fichero de tráfico (`nids.traffic`).
- Las alertas por flujo pasan por `AlertAggregator.add_linked` y se guardan
  como detalle (sin eco), con el `alert_id` de la alerta que las cubre si la
  hay; solo las alertas agregadas (ataques) van al archivo de alertas y a la
  consola.
"""

from __future__ import annotations

import argparse
import json
import logging
import math
import queue
import threading
import time
import uuid
from collections.abc import Callable
from pathlib import Path
from typing import Any

import numpy as np
import pandas as pd

from nids import traffic
from nids.aggregate import DEFAULT_PER_CLASS, AlertAggregator
from nids.alerts import AlertWriter
from nids.config import CLASSES
from nids.contract import FILES
from nids.features import in_scope, iter_flows, to_feature_matrix
from nids.models import Artifact, load_artifact
from nids.timefmt import ts_iso

log = logging.getLogger(__name__)

BENIGN = "Benigno"
GET_TIMEOUT_S = 0.5  # espera máxima por el primer flujo de un lote
DROP_LOG_INTERVAL_S = 1.0  # como mucho un aviso de descartes por segundo
_SENTINEL = object()
EPHEMERAL_MIN = 32768  # primer puerto efímero (rango por defecto de Linux)


# Formato de hora del contrato; vive en `nids.timefmt` para compartirlo con `nids.collect`.
_ts_iso = ts_iso


def _port(value) -> int:
    """Puerto como int; None o NaN (ICMP, filas raras) -> 0."""
    if value is None:
        return 0
    try:
        if math.isnan(value):
            return 0
    except TypeError:
        pass
    return int(value)


def is_swapped(row: dict[str, Any]) -> bool:
    """`True` si nfstream puso al servidor como origen: `src_port < EPHEMERAL_MIN <= dst_port`."""
    return _port(row["src_port"]) < EPHEMERAL_MIN <= _port(row["dst_port"])


def orient_endpoints(row: dict[str, Any]) -> tuple[str, int, str, int]:
    """Extremos de la alerta orientados cliente -> servidor.

    nfstream toma como origen el emisor del primer paquete que ve; si un
    fragmento de conexión empieza con la respuesta del servidor, el servidor
    (la víctima) sale como origen. El cliente es el que usa puerto efímero: si
    `src_port < EPHEMERAL_MIN <= dst_port` (`is_swapped`), se intercambian los
    extremos. En otro caso (ambos efímeros, ambos bajos o ya orientado) se deja
    el orden de nfstream. Solo afecta a la alerta, nunca a las features.
    """
    src_ip, dst_ip = str(row["src_ip"]), str(row["dst_ip"])
    src_port, dst_port = _port(row["src_port"]), _port(row["dst_port"])
    if is_swapped(row):
        return dst_ip, dst_port, src_ip, src_port
    return src_ip, src_port, dst_ip, dst_port


def _make_alert(row: dict[str, Any], label: str, confidence: float) -> dict:
    src_ip, src_port, dst_ip, dst_port = orient_endpoints(row)
    return {
        "flow_id": row["flow_id"],
        "ts": _ts_iso(row["bidirectional_last_seen_ms"]),
        "src_ip": src_ip,
        "src_port": src_port,
        "dst_ip": dst_ip,
        "dst_port": dst_port,
        "protocol": int(row["protocol"]),
        "label": label,
        "confidence": round(float(confidence), 4),
    }


def classify_rows(
    artifact: Artifact, rows: list[dict[str, Any]], confidence_threshold: float
) -> tuple[list[dict], list[dict]]:
    """Clasifica un lote de flujos. Devuelve `(alertas, baja_confianza)`.

    Un flujo cuya clase predicha no es `Benigno` va a alertas si su confianza
    (probabilidad de esa clase) es >= umbral, y a baja confianza si no. Los
    benignos no se devuelven.
    """
    if not rows:
        return [], []
    X = to_feature_matrix(pd.DataFrame(rows), artifact.use_dst_port)
    proba = artifact.predict_proba(X)
    idx = proba.argmax(axis=1)
    conf = proba[np.arange(len(rows)), idx]
    alerts: list[dict] = []
    lowconf: list[dict] = []
    for row, i, c in zip(rows, idx, conf):
        label = artifact.classes[int(i)]
        if label == BENIGN:
            continue
        target = alerts if c >= confidence_threshold else lowconf
        target.append(_make_alert(row, label, float(c)))
    return alerts, lowconf


def classify_flow(
    artifact: Artifact, flow_row: dict[str, Any], confidence_threshold: float
) -> dict | None:
    """Alerta para un flujo, o None si es benigno o no llega al umbral."""
    alerts, _ = classify_rows(artifact, [flow_row], confidence_threshold)
    return alerts[0] if alerts else None


def run_live(
    source: str,
    artifact_path: str,
    alerts_path: str,
    confidence_threshold: float = 0.8,
    queue_size: int = 10000,
    *,
    batch_size: int = 256,
    lowconf_path: str | None = None,
    agg_window_s: float = 60.0,
    agg_min_flows: int = 20,
    flows_path: str | None = None,
    agg_per_class: dict[str, tuple[float, int]] | None = None,
    traffic_path: str | None = None,
    _classify: Callable[..., tuple[list[dict], list[dict]]] = classify_rows,
) -> dict:
    """Captura de `source`, clasifica y escribe alertas hasta que acaba la
    fuente (fin del PCAP) o se pulsa Ctrl-C.

    Las alertas por flujo (confianza >= umbral) se escriben en `flows_path`
    (por defecto `<alerts>.flows.jsonl`, sin eco) y se agregan con
    `AlertAggregator(agg_window_s, agg_min_flows, per_class=agg_per_class)`
    (`None` = `DEFAULT_PER_CLASS`); las alertas agregadas van a `alerts_path` y
    a la consola, con la ventana de su clase. Cada alerta por flujo lleva el
    `flow_id` de su flujo y, si una alerta agregada la cubre (la que dispara o
    la que está en enfriamiento), su `alert_id`.

    Con `traffic_path`, cada flujo sacado de la cola (también los fuera de
    alcance, con `in_scope: false`) se escribe ahí con `traffic.traffic_record`.
    Cualquier error al escribirlo (disco lleno o una fila rara) se cuenta en
    `traffic_errors`, se avisa como mucho una vez por segundo y no detiene nada.

    Devuelve `{"flows", "flow_alerts", "alerts", "lowconf", "dropped",
    "out_of_scope", "traffic", "traffic_errors"}`: flujos clasificados (solo
    los que están en alcance), alertas por flujo, alertas agregadas, flujos
    sospechosos por debajo del umbral, flujos descartados por cola llena,
    flujos fuera de alcance (`in_scope`), que no se clasifican ni generan
    alerta ni entrada de baja confianza, líneas de tráfico escritas y errores
    al escribirlas. Las alertas de baja confianza solo se guardan si se da
    `lowconf_path`. `_classify` existe solo para los tests.
    """
    if batch_size < 1 or queue_size < 1:
        raise ValueError("batch_size y queue_size deben ser >= 1")
    # Valida los parámetros de agregación antes de cargar nada.
    aggregator = AlertAggregator(agg_window_s, agg_min_flows, per_class=agg_per_class)
    # Primero el artefacto: si no encaja con el extractor, falla antes de capturar.
    artifact = load_artifact(artifact_path)

    q: queue.Queue = queue.Queue(maxsize=queue_size)
    stop = threading.Event()
    errors: list[BaseException] = []
    dropped = 0

    def produce() -> None:
        nonlocal dropped
        last_log = 0.0
        logged = 0
        try:
            for flow in iter_flows(source):
                if stop.is_set():
                    break
                row = dict(zip(flow.keys(), flow.values()))
                try:
                    q.put_nowait(row)
                except queue.Full:
                    dropped += 1
                    now = time.monotonic()
                    if now - last_log >= DROP_LOG_INTERVAL_S:
                        log.warning(
                            "cola llena: %d flujos descartados (%d desde el último aviso)",
                            dropped, dropped - logged,
                        )
                        last_log, logged = now, dropped
        except BaseException as e:  # se relanza en el hilo principal
            errors.append(e)
        finally:
            # Centinela de fin; si el consumidor ya paró, no esperar para siempre.
            while not stop.is_set():
                try:
                    q.put(_SENTINEL, timeout=GET_TIMEOUT_S)
                    break
                except queue.Full:
                    continue

    stats = {"flows": 0, "flow_alerts": 0, "alerts": 0, "lowconf": 0, "dropped": 0,
             "out_of_scope": 0, "traffic": 0, "traffic_errors": 0}
    writer = AlertWriter(alerts_path, window_s=aggregator.window_s_for)
    flow_writer = AlertWriter(flows_path or _default_flows(alerts_path), echo=False)
    low_writer = AlertWriter(lowconf_path, echo=False) if lowconf_path else None
    traffic_writer = AlertWriter(traffic_path, echo=False) if traffic_path else None
    traffic_log = {"last": -math.inf, "logged": 0}

    def traffic_error(e: Exception) -> None:
        stats["traffic_errors"] += 1
        now = time.monotonic()
        if now - traffic_log["last"] >= DROP_LOG_INTERVAL_S:
            log.warning(
                "no se pudo escribir el tráfico en %s: %s (%d errores, %d desde el último aviso)",
                traffic_path, e, stats["traffic_errors"],
                stats["traffic_errors"] - traffic_log["logged"],
            )
            traffic_log["last"], traffic_log["logged"] = now, stats["traffic_errors"]

    def write_traffic(rows: list[dict], scope) -> None:
        for row, k in zip(rows, scope):
            try:
                traffic_writer.write(traffic.traffic_record(row, row["flow_id"], bool(k)))
            except Exception as e:  # noqa: BLE001 - escribir el tráfico nunca para la captura
                traffic_error(e)
            else:
                stats["traffic"] += 1
    producer = threading.Thread(target=produce, name="nids-capture", daemon=True)
    log.info("capturando de %s con el modelo %s", source, artifact_path)
    producer.start()
    try:
        done = False
        while not done:
            try:
                item = q.get(timeout=GET_TIMEOUT_S)
            except queue.Empty:
                continue
            batch: list[dict] = []
            while True:
                if item is _SENTINEL:
                    done = True
                    break
                item["flow_id"] = str(uuid.uuid4())
                batch.append(item)
                if len(batch) >= batch_size:
                    break
                try:
                    item = q.get_nowait()
                except queue.Empty:
                    break
            if not batch:
                continue
            keep = in_scope(pd.DataFrame(batch))
            if traffic_writer is not None:
                write_traffic(batch, keep)
            if not keep.all():
                stats["out_of_scope"] += int((~keep).sum())
                batch = [row for row, k in zip(batch, keep) if k]
                if not batch:
                    continue
            alerts, lowconf = _classify(artifact, batch, confidence_threshold)
            stats["flows"] += len(batch)
            stats["flow_alerts"] += len(alerts)
            stats["lowconf"] += len(lowconf)
            for a in alerts:
                fired, alert_id = aggregator.add_linked(a)
                if alert_id is not None:
                    a = {**a, "alert_id": alert_id}
                flow_writer.write(a)
                for agg in fired:
                    writer.write(agg)
                    stats["alerts"] += 1
            if low_writer is not None:
                for a in lowconf:
                    low_writer.write(a)
        producer.join()
    except KeyboardInterrupt:
        log.info("interrumpido por el usuario (Ctrl-C)")
    finally:
        stop.set()
        writer.close()
        flow_writer.close()
        if low_writer is not None:
            low_writer.close()
        if traffic_writer is not None:
            try:
                traffic_writer.close()
            except OSError as e:  # el último volcado también puede fallar
                log.warning("no se pudo cerrar el tráfico en %s: %s", traffic_path, e)
        stats["dropped"] = dropped
        log.info("estadísticas: %s", stats)
    if errors:
        raise errors[0]
    return stats


def _sibling(alerts_path: str, suffix: str) -> str:
    """`alerts.jsonl` -> `alerts<suffix>`; sin `.jsonl`, se añade el sufijo."""
    if alerts_path.endswith(".jsonl"):
        return alerts_path[: -len(".jsonl")] + suffix
    return alerts_path + suffix


def _default_lowconf(alerts_path: str) -> str:
    return _sibling(alerts_path, ".lowconf.jsonl")


def _default_flows(alerts_path: str) -> str:
    return _sibling(alerts_path, ".flows.jsonl")


def _parse_agg_class(value: str) -> tuple[str, tuple[float, int]]:
    """`CLASE=VENTANA:FLUJOS` -> (clase, (ventana_s, flujos)); ValueError si no es válido."""
    label, sep, rest = value.partition("=")
    window, sep2, flows = rest.partition(":")
    if not sep or not sep2 or label not in CLASSES:
        raise ValueError(f"formato CLASE=VENTANA:FLUJOS con CLASE en {CLASSES}: {value!r}")
    try:
        w, n = float(window), int(flows)
    except ValueError:
        raise ValueError(f"VENTANA debe ser un número y FLUJOS un entero: {value!r}") from None
    if not (w > 0 and math.isfinite(w)) or n < 1:
        raise ValueError(f"VENTANA debe ser > 0 y FLUJOS >= 1: {value!r}")
    return label, (w, n)


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(
        prog="python -m nids.live",
        description=(
            "Clasifica flujos en vivo (interfaz) o desde un PCAP y escribe alertas JSONL. "
            "Capturar de una interfaz necesita root o la capacidad CAP_NET_RAW."
        ),
    )
    parser.add_argument("--source", required=True, help="interfaz (p. ej. br-nids) o ruta a PCAP")
    parser.add_argument("--model", required=True, help="artefacto del modelo (.pt)")
    out = parser.add_mutually_exclusive_group(required=True)
    out.add_argument("--out-dir", default=None, metavar="DIR",
                     help="directorio de salida del contrato v1 (se crea): "
                          + ", ".join(FILES[k] for k in ("alerts", "flow_alerts", "lowconf",
                                                         "traffic")))
    out.add_argument("--alerts", default=None,
                     help="archivo JSONL de alertas agregadas (ataques), sin fichero de tráfico")
    parser.add_argument("--threshold", type=float, default=0.8,
                        help="confianza mínima para emitir alerta (por defecto 0.8)")
    parser.add_argument("--queue-size", type=int, default=10000,
                        help="tamaño máximo de la cola captura -> modelo (por defecto 10000)")
    parser.add_argument("--lowconf", default=None,
                        help="JSONL de sospechosos bajo el umbral (por defecto "
                             "<alerts>.lowconf.jsonl); no se admite con --out-dir")
    parser.add_argument("--flows", default=None,
                        help="JSONL de alertas por flujo (por defecto <alerts>.flows.jsonl); "
                             "no se admite con --out-dir")
    parser.add_argument("--agg-window", type=float, default=60.0,
                        help="ventana de agregación en segundos (por defecto 60)")
    parser.add_argument("--agg-min-flows", type=int, default=20,
                        help="flujos mínimos en la ventana para una alerta agregada (por defecto 20)")
    parser.add_argument("--agg-class", action="append", default=None, metavar="CLASE=VENTANA:FLUJOS",
                        help="ventana (s) y umbral propios de una clase; repetible "
                             "(por defecto FuerzaBruta=120:10)")
    args = parser.parse_args(argv)
    if args.out_dir is not None:
        for flag, value in (("--flows", args.flows), ("--lowconf", args.lowconf)):
            if value is not None:
                parser.error(f"{flag} no se admite con --out-dir (los nombres son fijos)")
    if not args.agg_window > 0:
        parser.error("--agg-window debe ser > 0")
    if args.agg_min_flows < 1:
        parser.error("--agg-min-flows debe ser >= 1")
    per_class = None
    if args.agg_class:
        per_class = dict(DEFAULT_PER_CLASS)
        for value in args.agg_class:
            try:
                label, params = _parse_agg_class(value)
            except ValueError as e:
                parser.error(f"--agg-class: {e}")
            per_class[label] = params
    if args.out_dir is not None:
        out_dir = Path(args.out_dir)
        out_dir.mkdir(parents=True, exist_ok=True)
        alerts_path = str(out_dir / FILES["alerts"])
        flows_path = str(out_dir / FILES["flow_alerts"])
        lowconf_path = str(out_dir / FILES["lowconf"])
        traffic_path = str(out_dir / FILES["traffic"])
    else:  # Fase 1: rutas derivadas de --alerts, sin fichero de tráfico
        alerts_path = args.alerts
        flows_path = args.flows
        lowconf_path = args.lowconf or _default_lowconf(args.alerts)
        traffic_path = None
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s")
    stats = run_live(
        args.source, args.model, alerts_path, args.threshold, args.queue_size,
        lowconf_path=lowconf_path,
        agg_window_s=args.agg_window, agg_min_flows=args.agg_min_flows,
        flows_path=flows_path, agg_per_class=per_class, traffic_path=traffic_path,
    )
    print(json.dumps(stats))


if __name__ == "__main__":
    main()
