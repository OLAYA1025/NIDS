"""Pipeline en vivo: nfstream -> cola acotada -> clasificador -> alertas JSONL.

La fuente puede ser una interfaz (captura real) o un PCAP (reproducción); el
código es el mismo en ambos casos porque `iter_flows` acepta los dos.

- Un hilo productor lee flujos con `iter_flows` y los mete en una cola de
  tamaño fijo. Si la cola está llena, el flujo se descarta y se cuenta (la
  captura nunca se bloquea esperando al modelo).
- El hilo principal saca flujos en lotes, descarta los fuera de alcance
  (`in_scope`: IGMP, multicast, broadcast) y clasifica el resto con
  `classify_rows`.
"""

from __future__ import annotations

import argparse
import json
import logging
import queue
import threading
import time
from collections.abc import Callable
from datetime import UTC, datetime
from typing import Any

import numpy as np
import pandas as pd

from nids.alerts import AlertWriter
from nids.features import in_scope, iter_flows, to_feature_matrix
from nids.models import Artifact, load_artifact

log = logging.getLogger(__name__)

BENIGN = "Benigno"
GET_TIMEOUT_S = 0.5  # espera máxima por el primer flujo de un lote
DROP_LOG_INTERVAL_S = 1.0  # como mucho un aviso de descartes por segundo
_SENTINEL = object()


def _ts_iso(ms) -> str:
    """Milisegundos desde epoch -> ISO 8601 en UTC con sufijo Z."""
    dt = datetime.fromtimestamp(int(ms) / 1000, tz=UTC)
    return dt.isoformat(timespec="milliseconds").replace("+00:00", "Z")


def _make_alert(row: dict[str, Any], label: str, confidence: float) -> dict:
    return {
        "ts": _ts_iso(row["bidirectional_last_seen_ms"]),
        "src_ip": str(row["src_ip"]),
        "src_port": int(row["src_port"]),
        "dst_ip": str(row["dst_ip"]),
        "dst_port": int(row["dst_port"]),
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
    _classify: Callable[..., tuple[list[dict], list[dict]]] = classify_rows,
) -> dict:
    """Captura de `source`, clasifica y escribe alertas hasta que acaba la
    fuente (fin del PCAP) o se pulsa Ctrl-C.

    Devuelve `{"flows", "alerts", "lowconf", "dropped", "out_of_scope"}`:
    flujos clasificados (solo los que están en alcance), alertas escritas,
    flujos sospechosos por debajo del umbral, flujos descartados por cola llena
    y flujos fuera de alcance (`in_scope`), que no se clasifican ni generan
    alerta ni entrada de baja confianza. Las alertas de baja confianza solo se guardan
    si se da `lowconf_path`. `_classify` existe solo para los tests.
    """
    if batch_size < 1 or queue_size < 1:
        raise ValueError("batch_size y queue_size deben ser >= 1")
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

    stats = {"flows": 0, "alerts": 0, "lowconf": 0, "dropped": 0, "out_of_scope": 0}
    writer = AlertWriter(alerts_path)
    low_writer = AlertWriter(lowconf_path, echo=False) if lowconf_path else None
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
            if not keep.all():
                stats["out_of_scope"] += int((~keep).sum())
                batch = [row for row, k in zip(batch, keep) if k]
                if not batch:
                    continue
            alerts, lowconf = _classify(artifact, batch, confidence_threshold)
            stats["flows"] += len(batch)
            stats["alerts"] += len(alerts)
            stats["lowconf"] += len(lowconf)
            for a in alerts:
                writer.write(a)
            if low_writer is not None:
                for a in lowconf:
                    low_writer.write(a)
        producer.join()
    except KeyboardInterrupt:
        log.info("interrumpido por el usuario (Ctrl-C)")
    finally:
        stop.set()
        writer.close()
        if low_writer is not None:
            low_writer.close()
        stats["dropped"] = dropped
        log.info("estadísticas: %s", stats)
    if errors:
        raise errors[0]
    return stats


def _default_lowconf(alerts_path: str) -> str:
    if alerts_path.endswith(".jsonl"):
        return alerts_path[: -len(".jsonl")] + ".lowconf.jsonl"
    return alerts_path + ".lowconf.jsonl"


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
    parser.add_argument("--alerts", required=True, help="archivo JSONL de alertas")
    parser.add_argument("--threshold", type=float, default=0.8,
                        help="confianza mínima para emitir alerta (por defecto 0.8)")
    parser.add_argument("--queue-size", type=int, default=10000,
                        help="tamaño máximo de la cola captura -> modelo (por defecto 10000)")
    parser.add_argument("--lowconf", default=None,
                        help="JSONL de sospechosos bajo el umbral (por defecto <alerts>.lowconf.jsonl)")
    args = parser.parse_args(argv)
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(message)s")
    stats = run_live(
        args.source, args.model, args.alerts, args.threshold, args.queue_size,
        lowconf_path=args.lowconf or _default_lowconf(args.alerts),
    )
    print(json.dumps(stats))


if __name__ == "__main__":
    main()
