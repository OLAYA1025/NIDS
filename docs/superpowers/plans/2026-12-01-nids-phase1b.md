# NIDS Fase 1b Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Corregir la separación de datos, filtrar tráfico fuera de alcance, añadir un tope opcional de tamaño de paquete y agregar alertas, para que el detector funcione en vivo sin falsos positivos constantes.

**Architecture:** Cambios sobre el paquete `nids` existente. Las decisiones de datos (separación por herramienta, filtro de alcance, tope de paquetes) se aplican igual en entrenamiento y en vivo. La agregación es un post-proceso nuevo entre el clasificador por flujo y el JSONL de alertas.

**Tech Stack:** Python 3.13 (uv), nfstream 6.6.0, pandas, pyarrow, scikit-learn, PyTorch CPU, pytest.

**Spec:** `docs/superpowers/specs/2026-11-30-nids-capture-and-model-design.md`, sección "Fase 1b".

## Global Constraints

- Todas las reglas de AGENTS.md siguen vigentes (seguridad de red, sin descargas, sin push).
- Clases: `Benigno`, `PortScan`, `DoS`, `DDoS`, `FuerzaBruta`. Las features no incluyen IPs, puertos de origen, MACs, ids ni marcas de tiempo.
- Separación nunca aleatoria. La validación y la selección de modelo nunca usan test.
- Filtro de alcance, tope de paquetes y preprocesado: una sola implementación, usada igual en entrenamiento y en vivo.
- Tope de paquetes: `PS_CAP_BYTES = 1514`; columnas `*_min_ps`, `*_mean_ps`, `*_max_ps` a 1514 y `*_stddev_ps` a 757.
- Agregación por defecto: `window_s = 60`, `min_flows = 30` (se recalibra después con datos), regla de destino con al menos 3 orígenes distintos.
- Los artefactos existentes (`format_version` 1) siguen cargando (sin tope).
- `movil.pcap` no se usa para entrenar.
- Tests rápidos, salida limpia, TDD, commits pequeños con prefijo.

## Review Focus

1. Ráfagas de flujos fuera de orden temporal (nfstream emite al expirar): la agregación no debe perder ni duplicar alertas por eso.
2. Un ataque que dispara a la vez la clave de origen y la de destino: no debe producir dos alertas agregadas para el mismo ataque de un solo origen.
3. Datasets procesados sin calendario (`--schedule` ausente o archivo no encontrado): error claro, sin entrenar con la separación antigua en silencio.
4. Artefactos v1 cargados con el código nuevo: siguen clasificando igual que antes (sin tope).
5. Flujos con IPs no parseables o vacías en el filtro de alcance: se consideran en alcance, sin excepción.

## File Structure

- `src/nids/labeling.py`: nombre de ventana de ataque por flujo.
- `src/nids/dataset.py`: separación por grupo, filtro en `load_splits`.
- `src/nids/features.py`: `in_scope`.
- `src/nids/models.py`: tope de paquetes y artefacto v2.
- `src/nids/evaluate.py`: recall por herramienta.
- `src/nids/train.py`: flags `--schedule`, `--cap-packet-size`, informes nuevos.
- `src/nids/aggregate.py` (nuevo): agregación de alertas.
- `src/nids/alerts.py`, `src/nids/live.py`: integración de filtro y agregación.
- `docs/runbook-live-validation.md`, `docs/dataset-howto.md`, `README.md`, `AGENTS.md`.

---

### Task 1: Separación por herramienta de ataque

**Files:**
- Modify: `src/nids/labeling.py`, `src/nids/dataset.py`, `src/nids/evaluate.py`, `src/nids/train.py`
- Test: `tests/test_labeling.py`, `tests/test_dataset.py`, `tests/test_evaluate.py`, `tests/test_train.py`

**Interfaces:**
- Produces:
  - `AttackWindow` gana el campo `name: str = ""` al final; `load_schedule` lo rellena con `entry["name"]`.
  - `attack_names(df, schedule, tz) -> pd.Series` (nombre de la ventana o `""`), que comparte con `label_flows` un único helper privado de emparejamiento (sin duplicar la lógica de ventanas, fin de segundo ni primera coincidencia).
  - `temporal_split(df, train_frac=0.7, gap_s=120, group_col="label")`.
  - `load_splits(processed_dir, days, train_frac=0.7, gap_s=120, schedule=None)`: con `schedule`, añade columnas `attack` y `split_group = label + "|" + attack` y separa por `split_group`.
  - `recall_by_group(y_true, y_pred, groups) -> dict[str, dict]` con `recall` y `support` por grupo no vacío.
  - `train.py`: `--schedule` (por defecto `data/attack_schedule.yaml`; si no existe, error claro y código 1). `split_train_val` usa `split_group` si existe. Imprime una tabla de flujos por herramienta en train/val/test y guarda `recall_by_attack` en cada `report_<modelo>.json` y en `report_comparison.md`.

- [ ] **Step 1: Tests que fallan.** `test_attack_names_matches_label_windows`; `test_temporal_split_by_group_puts_every_tool_on_both_sides` (dos herramientas con la misma etiqueta en franjas horarias distintas: las dos aparecen en train y en test); `test_load_splits_with_schedule_adds_attack_columns`; `test_load_splits_without_schedule_keeps_old_behavior`; `test_recall_by_group`; `test_train_cli_missing_schedule_fails_clearly`; `test_split_train_val_uses_split_group`.
- [ ] **Step 2: Ejecutar y ver el fallo.**
- [ ] **Step 3: Implementar.**
- [ ] **Step 4: Tests en verde, suite completa.**
- [ ] **Step 5: Commit** `fix: split train/test per attack tool`.

### Task 2: Filtro de alcance

**Files:**
- Modify: `src/nids/features.py`, `src/nids/dataset.py`, `src/nids/live.py`
- Test: `tests/test_features.py`, `tests/test_dataset.py`, `tests/test_live.py`

**Interfaces:**
- Produces:
  - `in_scope(df) -> np.ndarray[bool]`: False si `protocol == 2` (IGMP), si `dst_ip` es multicast (IPv4 224.0.0.0/4, IPv6 ff00::/8) o si `dst_ip == "255.255.255.255"`. Vectorizado sobre IPs únicas con `ipaddress`; IPs no parseables cuentan como en alcance.
  - `load_splits(..., scope_filter: bool = True)` aplica `in_scope` a cada día antes de separar.
  - `run_live` descarta los flujos fuera de alcance antes de clasificar y añade `out_of_scope` a sus estadísticas.

- [ ] **Step 1: Tests que fallan.** `test_in_scope_drops_igmp_multicast_broadcast` (casos: IGMP, 224.0.0.251, ff02::fb, 255.255.255.255 fuera; 8.8.8.8, 192.168.50.1, 2001:db8::1, IP vacía o "nan" dentro); `test_load_splits_applies_scope_filter`; `test_run_live_skips_out_of_scope_flows` (PCAP con mDNS multicast y TCP: stats `out_of_scope > 0` y ninguna alerta del mDNS).
- [ ] **Step 2–4:** fallo, implementación, verde, suite completa.
- [ ] **Step 5: Commit** `feat: scope filter for multicast, broadcast and IGMP`.

### Task 3: Tope de tamaño de paquete y artefacto v2

**Files:**
- Modify: `src/nids/models.py`, `src/nids/train.py`
- Test: `tests/test_models.py`, `tests/test_train.py`

**Interfaces:**
- Produces:
  - `PS_CAP_BYTES = 1514`, `cap_packet_sizes(X, feature_columns) -> ndarray` (copia; valores de la Global Constraint).
  - `Artifact` gana `cap_ps: bool = False`; `predict_proba` aplica `cap_packet_sizes` antes de `preprocess` si `cap_ps`.
  - `save_artifact(..., cap_ps=False)`; `FORMAT_VERSION = 2`; `load_artifact` acepta v1 (con `cap_ps=False`) y v2.
  - `train.py --cap-packet-size`: aplica el tope a X de train, val y test para todos los modelos (RF incluido), lo guarda en el artefacto, y añade `_cap` al sufijo de archivos (combinable con `_dstport`).
  - Cada informe incluye `test_sin_superpaquetes`: la evaluación (`evaluate`) del test restringido a flujos con `bidirectional_max_ps <= 1514` del test original; y `report_comparison.md` muestra su macro-F1 y recall por clase en una tabla aparte.

- [ ] **Step 1: Tests que fallan.** `test_cap_packet_sizes_caps_only_ps_columns`; `test_artifact_cap_ps_roundtrip_and_applied_in_predict`; `test_load_v1_artifact_still_works` (escribe un payload v1 a mano); `test_train_cli_cap_packet_size_writes_cap_files`; `test_report_has_parity_section`.
- [ ] **Step 2–4:** fallo, implementación, verde, suite completa.
- [ ] **Step 5: Commit** `feat: optional packet-size cap stored in the artifact`.

### Task 4: Agregación de alertas

**Files:**
- Create: `src/nids/aggregate.py`, `tests/test_aggregate.py`
- Modify: `src/nids/alerts.py`, `src/nids/live.py`, `tests/test_live.py`

**Interfaces:**
- Produces:
  - `class AlertAggregator(window_s: float = 60.0, min_flows: int = 30, min_sources_dst: int = 3)` con `add(alert: dict) -> list[dict]`. Usa el tiempo del flujo (`alert["ts"]`), no el reloj. Mantiene por clave los flujos de la última ventana, tomando como "ahora" el mayor `ts` visto (tolera desorden). Claves: (`origen`, `src_ip`, `label`) y (`destino`, `dst_ip`, `label`); la de destino solo dispara si hay al menos `min_sources_dst` orígenes distintos. Al disparar una clave: emite, vacía su ventana y no vuelve a disparar hasta `ts + window_s`. Un flujo que hace disparar la clave de origen no cuenta para la de destino.
  - Alerta agregada: `{"ts", "type": "agregada", "label", "role", "ip", "flows", "confidence" (media, 4 decimales), "first_ts", "last_ts", "dst_ports" (hasta 10 distintos, ordenados), "peers" (nº de IPs del otro extremo)}`.
  - `replay_aggregation(alerts, window_s=60.0, min_flows=30, min_sources_dst=3) -> list[dict]` (función pura, para calibrar).
  - `AlertWriter.write` imprime un formato legible para alertas agregadas y el actual para las de flujo.
  - `run_live(..., agg_window_s=60.0, agg_min_flows=30, flows_path=None)`: `alerts_path` recibe las alertas agregadas (con eco en consola); las de flujo van a `flows_path` (por defecto `<alerts>.flows.jsonl`, sin eco). Estadísticas: `flows`, `flow_alerts`, `alerts` (agregadas), `lowconf`, `dropped`, `out_of_scope`.
  - CLI: `--agg-window` (60), `--agg-min-flows` (30), `--flows`.

- [ ] **Step 1: Tests que fallan.** `test_below_min_flows_no_alert`; `test_fires_once_at_min_flows_with_cooldown`; `test_window_expires_old_flows`; `test_out_of_order_flows_counted`; `test_destination_rule_needs_distinct_sources`; `test_single_source_attack_gives_one_alert` (no duplica origen y destino); `test_replay_aggregation_matches_incremental`; `test_run_live_writes_aggregated_and_flow_files` (PCAP de barrido SYN→RST con `agg_min_flows` pequeño).
- [ ] **Step 2–4:** fallo, implementación, verde, suite completa (actualizar los tests de Task 8 de la Fase 1 que cambien de contrato).
- [ ] **Step 5: Commit** `feat: aggregate per-flow alerts into attack alerts`.

### Task 5: Documentación

**Files:**
- Modify: `docs/runbook-live-validation.md`, `docs/dataset-howto.md`, `README.md`, `AGENTS.md`

- [ ] **Step 1: Runbook.**
  - Nuevo paso antes de atacar: comprobar ufw (`sudo ufw status verbose`), abrir el laboratorio con `sudo ufw allow in on br-nids from 192.168.50.0/24` y quitarlo al final con `sudo ufw delete allow in on br-nids from 192.168.50.0/24`.
  - Comprobación: `sudo ip netns exec atk nmap -sS -p 1-100 192.168.50.1` debe mostrar "closed", no "filtered".
  - Explicar en español sencillo la agregación, los tres archivos (`alerts.jsonl` agregadas, `alerts.flows.jsonl`, `alerts.lowconf.jsonl`) y cómo leerlos.
  - Prueba de falsos positivos reproducible: `uv run python -m nids.live --source ~/movil.pcap --model artifacts/best.pt --alerts /tmp/movil-alerts.jsonl` debe dar 0 alertas agregadas.
  - Tabla de resultados esperados actualizada.
- [ ] **Step 2: dataset-howto y README.** Comando de entrenamiento con `--schedule` y `--cap-packet-size`, qué significan los informes nuevos (recall por herramienta, tabla sin super-paquetes).
- [ ] **Step 3: AGENTS.md.** Comandos actualizados.
- [ ] **Step 4: Commit** `docs: runbook and guides for phase 1b`.

---

## Después de las tareas (orquestador)

Reentrenar con y sin `--cap-packet-size`, elegir con la métrica de paridad, calibrar `min_flows` con `movil.pcap` (0 alertas agregadas) y con las predicciones de test por herramienta, fijar el valor por defecto en el código si cambia, y documentar los resultados.
