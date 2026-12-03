# NIDS Fase 1c Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Que el detector reconozca escaneos contra equipos Wi-Fi (latencia alta), que la alerta nombre al atacante correcto y que la fuerza bruta lenta produzca alerta agregada.

**Architecture:** Aumento de datos de latencia solo en entrenamiento (las features en vivo no cambian). Orientación cliente/servidor de cada alerta por flujo antes de la agregación. Umbrales de agregación por clase.

**Tech Stack:** Python 3.13 (uv), PyTorch CPU, pandas, pytest.

**Spec:** `docs/superpowers/specs/2026-11-30-nids-capture-and-model-design.md` (secciones Fase 1b y Fase 1c).

## Global Constraints

- Reglas de AGENTS.md vigentes. Features sin IPs, puertos de origen, MACs, ids ni marcas de tiempo.
- El aumento de latencia solo modifica el train (nunca validación ni test) y nunca la extracción ni el preprocesado.
- La orientación solo cambia los campos de la alerta (`src_ip`, `src_port`, `dst_ip`, `dst_port`), nunca las features.
- Puertos efímeros: `EPHEMERAL_MIN = 32768`.
- Valores por defecto de agregación: ventana 60 s y 20 flujos; FuerzaBruta 120 s y 10 flujos (se recalibra después).
- Artefactos existentes siguen cargando. Tests rápidos, salida limpia, TDD, commits pequeños.

## Review Focus

1. Flujos de 1 solo paquete o sin respuesta: el aumento no debe crear tiempos negativos ni NaN.
2. Puertos ambos efímeros o ambos bajos: la orientación no cambia nada.
3. Un artefacto entrenado sin aumento: el detector y la carga funcionan igual.
4. Clase sin umbral propio: usa el por defecto.
5. Reproducibilidad: el aumento usa la semilla del entrenamiento.

---

### Task 1: Aumento de datos de latencia

**Files:** Modify `src/nids/models.py`, `src/nids/train.py`; tests en `tests/test_models.py`, `tests/test_train.py`.

**Interfaces:**
- `augment_latency(X: ndarray, feature_columns: list[str], rng: np.random.Generator, max_rtt_ms: float = 300.0, p: float = 0.5) -> ndarray` (copia float32). Cada fila se elige con probabilidad `p`. Para las elegidas con `src2dst_packets >= 1` y `dst2src_packets >= 1` se sortea `r` log-uniforme en [0.1, max_rtt_ms] ms y:
  - `bidirectional_duration_ms += r`;
  - `src2dst_duration_ms += r` si `src2dst_packets >= 2`;
  - `bidirectional_max_piat_ms = max(valor, r)`;
  - `bidirectional_mean_piat_ms = bidirectional_duration_ms_nuevo / max(bidirectional_packets - 1, 1)`;
  - si `bidirectional_packets == 2`: `bidirectional_min_piat_ms = r` y `bidirectional_stddev_piat_ms = 0`.
  - Las demás columnas no cambian. Filas no elegidas o sin respuesta: idénticas.
- `train_model(..., augment: Callable[[ndarray, np.random.Generator], ndarray] | None = None)`: si hay `augment`, cada época se aumenta el train crudo con un generador sembrado con `seed + época` y se preprocesa con la media/desviación calculadas sobre el train SIN aumentar. Validación sin aumento.
- `train.py --augment-latency`: aplica `augment_latency` (después del tope de paquetes si está activo) a las redes; el Random Forest recibe una copia aumentada una sola vez con `seed`. Sufijo de archivos `_lat` (después de `_dstport` y `_cap`). El informe lo indica.

- [ ] Tests que fallan: `test_augment_latency_two_packet_flow_shifts_duration_and_piat`, `test_augment_latency_leaves_unanswered_and_unselected_rows`, `test_augment_latency_never_negative_or_nan`, `test_train_model_with_augment_is_reproducible`, `test_train_cli_augment_latency_writes_lat_files`.
- [ ] Implementar, verde, suite completa.
- [ ] Commit `feat: latency augmentation for training`.

### Task 2: Orientación de alertas y umbrales por clase

**Files:** Modify `src/nids/live.py`, `src/nids/aggregate.py`; tests en `tests/test_live.py`, `tests/test_aggregate.py`.

**Interfaces:**
- `orient_endpoints(row: dict) -> tuple[src_ip, src_port, dst_ip, dst_port]`: si `src_port < EPHEMERAL_MIN <= dst_port`, intercambia los extremos (el que usa puerto efímero es el cliente). Si no, deja el orden de nfstream. `_make_alert` usa esta función.
- `AlertAggregator(window_s=60.0, min_flows=20, min_sources_dst=3, per_class: dict[str, tuple[float, int]] | None = None)`: `per_class[label] = (window_s, min_flows)` sustituye los valores para esa clase (ventana, umbral, tope por origen de la regla de destino y enfriamiento). Por defecto `per_class = {"FuerzaBruta": (120.0, 10)}`. `replay_aggregation` acepta `per_class`.
- CLI de `nids.live`: `--agg-class CLASE=VENTANA:FLUJOS` repetible (por ejemplo `--agg-class FuerzaBruta=120:10`), validado.

- [ ] Tests que fallan: `test_orient_swaps_server_first_flow`, `test_orient_keeps_when_both_ephemeral_or_both_low`, `test_alert_uses_oriented_endpoints`, `test_per_class_threshold_fires_bruteforce_slowly`, `test_default_class_unchanged`, `test_cli_agg_class_parsing`.
- [ ] Implementar, verde, suite completa.
- [ ] Commit `feat: client-side alert orientation and per-class aggregation`.

### Task 3: Documentación

- [ ] Runbook: explicar el problema de latencia (escaneo al móvil), el comando de entrenamiento con `--augment-latency`, el modelo recomendado resultante, el umbral de FuerzaBruta y la limitación de slowhttptest (ver spec Fase 1c).
- [ ] Commit `docs: phase 1c`.

## Después (orquestador)

Reentrenar con `--cap-packet-size --augment-latency`, evaluar con el escaneo sintético por RTT, `movil.pcap`, `lab-ataques.pcap` y el test de CIC; calibrar el umbral de FuerzaBruta.
