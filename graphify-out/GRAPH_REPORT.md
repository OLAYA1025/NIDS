# Graph Report - NIDS  (2026-12-02)

## Corpus Check
- Corpus is ~47,490 words - fits in a single context window. You may not need a graph.

## Summary
- 763 nodes · 1761 edges · 35 communities (33 shown, 2 thin omitted)
- Extraction: 86% EXTRACTED · 14% INFERRED · 0% AMBIGUOUS · INFERRED: 253 edges (avg confidence: 0.91)
- Token cost: 0 input · 0 output

## Community Hubs (Navigation)
- Construcción del dataset (nfstream + parquet)
- Agregador de alertas
- Calendario y etiquetas de CIC-IDS2017
- Etiquetado y separación por herramienta
- Tests de evaluación y scripts
- Plan Fase 1 y validación en vivo
- CLI de entrenamiento e informes
- Clasificación por flujo y orientación
- Configuración de agregación
- Captura en vivo (nfstream)
- Columnas de features y aumento de latencia
- Preprocesado y artefactos del modelo
- Escritor de alertas
- Separación train/validación
- Entrenamiento de redes (models.py)
- Arquitecturas ResidualMLP y CNN1D
- Guía del dataset CIC-IDS2017
- Runbook de validación en vivo
- Línea base Random Forest y métricas
- Configuración única (config.py)
- Fase 1c: latencia y modelo recomendado
- PCAP sintéticos para tests
- Reglas para agentes (AGENTS.md)
- Limitaciones conocidas y Fase 2
- Script net-up.sh (AP/router)
- Reglas técnicas del pipeline
- Ataques del laboratorio
- Script net-down.sh y reversión
- Esquema del calendario YAML
- Formato y niveles de alerta
- Super-paquetes y paridad con vivo
- README y estado del proyecto
- CLI del detector en vivo
- Ventana deslizante del agregador
- Paquete nids

## God Nodes (most connected - your core abstractions)
1. `AlertAggregator` - 53 edges
2. `feature_columns()` - 36 edges
3. `_flow()` - 31 edges
4. `run()` - 31 edges
5. `_feed()` - 30 edges
6. `label_flows()` - 28 edges
7. `run_live()` - 27 edges
8. `main()` - 24 edges
9. `NIDS Capture and Model Design (Fase 1 spec)` - 22 edges
10. `load_artifact()` - 21 edges

## Surprising Connections (you probably didn't know these)
- `Alerta agregada (20 flujos/60 s; 3 orígenes a un destino)` --implements--> `AlertAggregator`  [INFERRED]
  docs/runbook-live-validation.md → src/nids/aggregate.py
- `Task 4: Alert Aggregation` --references--> `AlertAggregator`  [INFERRED]
  docs/superpowers/plans/2026-12-01-nids-phase1b.md → src/nids/aggregate.py
- `Task 2: Alert Orientation and Per-Class Thresholds` --references--> `AlertAggregator`  [INFERRED]
  docs/superpowers/plans/2026-12-02-nids-phase1c.md → src/nids/aggregate.py
- `Task 4: Alert Aggregation` --references--> `replay_aggregation()`  [INFERRED]
  docs/superpowers/plans/2026-12-01-nids-phase1b.md → src/nids/aggregate.py
- `Task 2: Alert Orientation and Per-Class Thresholds` --references--> `replay_aggregation()`  [INFERRED]
  docs/superpowers/plans/2026-12-02-nids-phase1c.md → src/nids/aggregate.py

## Import Cycles
- None detected.

## Hyperedges (group relationships)
- **Pipeline en vivo captura→nfstream→filtro→modelo→agregación→alertas** — readme_nfstream, readme_filtro_fuera_de_alcance, readme_residualmlp, readme_cola_acotada, readme_alerta_agregada, src_nids_live, src_nids_aggregate, src_nids_alerts [EXTRACTED 1.00]
- **Ataques de validación en vivo desde atk** — docs_runbook_live_validation_namespace_atk, docs_runbook_live_validation_ataque_portscan, docs_runbook_live_validation_ataque_slowhttptest, docs_runbook_live_validation_ataque_hydra, docs_runbook_live_validation_ataque_hping3, docs_runbook_live_validation_ataque_escaneo_movil, docs_runbook_live_validation_tabla_de_resultados [EXTRACTED 1.00]
- **Del PCAP al modelo: build→etiquetado→split temporal→entrenamiento con tope y latencia** — docs_dataset_howto_pcap, docs_dataset_howto_dataset_build, docs_dataset_howto_attack_schedule_yaml, docs_dataset_howto_separacion_temporal, docs_dataset_howto_cap_packet_size, docs_dataset_howto_augment_latency, docs_dataset_howto_artefactos_por_variante [INFERRED 0.85]
- **Train/Live Domain-Shift Fixes across Phases** — docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_reprocess_pcaps_with_nfstream, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_packet_size_cap, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_latency_augmentation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_scope_filter [INFERRED 0.85]
- **Training Pipeline (extract, label, split, train, evaluate)** — docs_superpowers_plans_2026_11_30_nids_phase1_task3_flow_extraction, docs_superpowers_plans_2026_11_30_nids_phase1_task4_labeling, docs_superpowers_plans_2026_11_30_nids_phase1_task5_dataset_split, docs_superpowers_plans_2026_11_30_nids_phase1_task6_rf_eval, docs_superpowers_plans_2026_11_30_nids_phase1_task7_dl_classifiers [EXTRACTED 1.00]
- **Live Alert Post-processing (orientation, aggregation, per-class thresholds)** — docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_ephemeral_port_orientation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_alert_aggregation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_per_class_aggregation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_confidence_threshold [INFERRED 0.75]

## Communities (35 total, 2 thin omitted)

### Community 0 - "Construcción del dataset (nfstream + parquet)"
Cohesion: 0.05
Nodes (48): timezone, Task 5: Dataset and Temporal Split, build_day(), _fmt_ms(), load_splits(), main(), _parser(), _print_stats() (+40 more)

### Community 1 - "Agregador de alertas"
Cohesion: 0.08
Nodes (39): AlertAggregator, _label(), replay_aggregation(), _feed(), _flow(), _iso(), test_alert_ts_not_before_last_ts(), test_below_min_flows_no_alert() (+31 more)

### Community 2 - "Calendario y etiquetas de CIC-IDS2017"
Cohesion: 0.06
Nodes (36): Attempted Flows (no forward payload) -> Benign, CICFlowMeter v3 Flow Direction Bug, CIC-IDS2017 Attack Schedule Notes, Engelen CNS 2022 Relabelled Update (unread), [S3] Engelen et al. labelling_CSV_flows.py (WTMC2021-Code), [S2] Engelen, Rimmer, Joosen - Troubleshooting an Intrusion Detection Dataset: the CICIDS2017 Case Study (WTMC 2021), Friday: PortScan, DDoS LOIT (Botnet ARES out of scope), Known CIC-IDS2017 Labeling Discrepancies (+28 more)

### Community 3 - "Etiquetado y separación por herramienta"
Cohesion: 0.09
Nodes (36): Task 4: CIC-IDS2017 Labeling, Recall by Attack Tool (recall_by_attack), split_group = label|attack, Task 1: Split per Attack Tool, _as_list(), attack_names(), AttackWindow, _epoch_ms() (+28 more)

### Community 4 - "Tests de evaluación y scripts"
Cohesion: 0.09
Nodes (36): _evaluate_strict(), test_evaluate_absent_class_predicted_counts_as_error_not_in_macro(), test_evaluate_handles_class_absent_in_test(), test_evaluate_perfect_prediction_gives_macro_f1_one(), test_evaluate_reports_zero_recall_for_missed_class(), test_recall_by_group(), run(), test_attacker_ns_down_dry_run_idempotent() (+28 more)

### Community 5 - "Plan Fase 1 y validación en vivo"
Cohesion: 0.07
Nodes (33): atk Network Namespace (192.168.50.200), NIDS Fase 1 Implementation Plan (nine tasks), superpowers:subagent-driven-development, Task 3: Flow Extraction (training and live), Task 9: Live Validation, nmap, hping3, hydra, Bounded Queue between Extractor and Classifier, br-nids Bridge (LAN interface) (+25 more)

### Community 6 - "CLI de entrenamiento e informes"
Cohesion: 0.11
Nodes (11): recall_by_group(), Artifact, attack_count_table(), class_count_table(), format_parity_section(), _label_indices(), main(), _parser() (+3 more)

### Community 7 - "Clasificación por flujo y orientación"
Cohesion: 0.13
Nodes (17): Task 8: Alerts and Live Pipeline, classify_flow(), classify_rows(), _make_alert(), orient_endpoints(), _port(), _ts_iso(), _row() (+9 more)

### Community 8 - "Configuración de agregación"
Cohesion: 0.13
Nodes (6): Agregación FuerzaBruta=120:10 por origen y destino, Comandos del proyecto, _ts_ms(), _default_flows(), _default_lowconf(), _sibling()

### Community 9 - "Captura en vivo (nfstream)"
Cohesion: 0.10
Nodes (15): iter_flows(), _streamer(), run_live(), produce(), _scope_pcap(), test_run_live_calibrated_defaults(), test_run_live_full_queue_drops_and_counts(), slow_classify() (+7 more)

### Community 10 - "Columnas de features y aumento de latencia"
Cohesion: 0.16
Nodes (14): feature_columns(), augment_latency(), test_run_live_rejects_artifact_with_wrong_columns(), _lat_row(), _synthetic_day(), test_augment_latency_keeps_piat_stats_consistent(), test_augment_latency_leaves_unanswered_and_unselected_rows(), test_augment_latency_missing_column_raises() (+6 more)

### Community 11 - "Preprocesado y artefactos del modelo"
Cohesion: 0.17
Nodes (16): cap_packet_sizes(), load_artifact(), preprocess(), save_artifact(), test_artifact_cap_ps_roundtrip_and_applied_in_predict(), test_artifact_roundtrip_gives_same_predictions(), test_artifact_with_dst_port_loads(), test_cap_packet_sizes_caps_only_ps_columns() (+8 more)

### Community 12 - "Escritor de alertas"
Cohesion: 0.18
Nodes (8): AlertWriter, artifact(), test_alert_writer_appends_valid_jsonl(), test_alert_writer_prints_aggregated_alerts(), test_alert_writer_prints_target(), test_alert_writer_uses_class_window(), test_alert_writer_without_echo_prints_nothing(), tiny_rows()

### Community 13 - "Separación train/validación"
Cohesion: 0.18
Nodes (14): split_train_val(), _benign_day(), _ps_day(), _run_cli(), test_report_has_parity_section(), test_split_train_val_uses_split_group(), test_train_cli_augment_latency_changes_rf_train_only(), test_train_cli_augment_latency_writes_lat_files() (+6 more)

### Community 14 - "Entrenamiento de redes (models.py)"
Cohesion: 0.19
Nodes (6): _class_names(), class_weights(), fit_scaler(), _predict_logits(), _signed_log(), train_model()

### Community 15 - "Arquitecturas ResidualMLP y CNN1D"
Cohesion: 0.15
Nodes (7): Task 7: Deep Learning Classifiers, CNN1D, _ResidualBlock, ResidualMLP, test_train_model_with_augment_is_reproducible(), aug(), run()

### Community 16 - "Guía del dataset CIC-IDS2017"
Cohesion: 0.17
Nodes (13): Cómo preparar el dataset CIC-IDS2017, Artefactos por variante (best.pt, best_cap.pt, best_cap_lat.pt), data/attack_schedule.yaml (calendario de ataques), CIC-IDS2017 (Canadian Institute for Cybersecurity), nids.dataset build / stats, Engelen, Rimmer y Joosen, WTMC 2021, Filtro IGMP/multicast/broadcast antes de separar, Flujo (nfstream) (+5 more)

### Community 17 - "Runbook de validación en vivo"
Cohesion: 0.18
Nodes (13): Validación en vivo del NIDS (runbook), Paso 10: apagar todo y revertir reglas, Contadores de salida (flows, flow_alerts, alerts, lowconf, dropped, out_of_scope), Regla DHCP puerto 67, Falsas alarmas con tráfico normal (móvil 15 min), Herramientas: nmap, hping3, hydra, slowhttptest, jq, sshd, ethtool, artifacts/live_results.md, Prueba reproducible con movil.pcap (23 min) (+5 more)

### Community 18 - "Línea base Random Forest y métricas"
Cohesion: 0.17
Nodes (8): Task 6: Random Forest Baseline and Evaluation, evaluate(), format_report(), _row(), train_random_forest(), test_format_report_contains_models_and_classes(), test_format_report_includes_recall_by_attack_table(), test_train_random_forest_fits_string_labels()

### Community 19 - "Configuración única (config.py)"
Cohesion: 0.14
Nodes (7): Flujo, Idle timeout 15 s, Task 1: Project and Environment, use_dst_port Experiment, Mapa del repositorio, test_feature_columns_are_unique_and_not_aliased(), test_feature_columns_exclude_topology()

### Community 20 - "Fase 1c: latencia y modelo recomendado"
Cohesion: 0.19
Nodes (10): Aumento de datos (data augmentation), Aleatorización de dominio, Época, Modelo recomendado best_cap_lat.pt, Modelo anterior best_cap.pt, Aleatorización de dominio (domain randomization), Resultados de calibración, Validación en vivo de cierre de la Fase 1 (+2 more)

### Community 21 - "PCAP sintéticos para tests"
Cohesion: 0.19
Nodes (5): build_tiny_packets(), add(), empty_pcap(), _pkt(), tiny_pcap()

### Community 22 - "Reglas para agentes (AGENTS.md)"
Cohesion: 0.20
Nodes (9): AGENTS.md: guía para agentes, Convenciones (TDD, commits con prefijo, respuestas en español), Diseño aprobado 2026-11-30 (spec), Scripts de red con --dry-run, reversibles e idempotentes, Entorno (uv, Python 3.13, CPU, interfaces), Ledger del orquestador (.superpowers/sdd/), Plan de implementación Fase 1 (nueve tareas), Roles y modelos (orquestador, implementador, lector de documentos) (+1 more)

### Community 23 - "Limitaciones conocidas y Fase 2"
Cohesion: 0.23
Nodes (8): DoS Hulk domina la clase DoS, DoS lento del dataset en trozos (idle timeout 15 s), Limitaciones conocidas de las etiquetas, Sin inundación SYN en el dataset, slowhttptest detectado como FuerzaBruta, Limitaciones (validación en vivo), Tráfico entre clientes Wi-Fi no garantizado, Limitaciones conocidas (README)

### Community 24 - "Script net-up.sh (AP/router)"
Cohesion: 0.35
Nodes (10): die(), offload_long_name(), rollback(), run(), save_offloads(), set_offloads(), net-up.sh script, usage() (+2 more)

### Community 25 - "Reglas técnicas del pipeline"
Cohesion: 0.22
Nodes (4): Cola acotada captura→clasificación, Clases Benigno, PortScan, DoS, DDoS, FuerzaBruta, nfstream, ResidualMLP (perceptrón multicapa residual)

### Community 26 - "Ataques del laboratorio"
Cohesion: 0.33
Nodes (8): Ataque 6.5 escaneo al móvil, Ataque 6.4 inundación SYN hping3, Ataque 6.3 hydra contra SSH, Ataque 6.1 escaneo nmap -sS, Ataque 6.2 slowhttptest (DoS lento), Grabación lab-ataques.pcap, Namespace atacante atk (192.168.50.200), Tabla de resultados

### Community 27 - "Script net-down.sh y reversión"
Cohesion: 0.42
Nodes (7): Task 2: AP/Router Network Scripts, die(), run(), net-down.sh script, stop_pidfile(), usage(), warn()

### Community 28 - "Esquema del calendario YAML"
Cohesion: 0.25
Nodes (8): attacks, attacker_ip, date, end, label, name, start, victim_ip

### Community 29 - "Formato y niveles de alerta"
Cohesion: 0.32
Nodes (6): Alerta por flujo (alerts.flows.jsonl), alerts.lowconf.jsonl (confianza baja), Confianza y umbral 0,8, Ficheros alerts.jsonl / alerts.flows.jsonl / alerts.lowconf.jsonl, Formato JSON de alerta agregada (label, role, ip, target, flows, dst_ports, peers), Alerta agregada (alerts.jsonl)

### Community 30 - "Super-paquetes y paridad con vivo"
Cohesion: 0.29
Nodes (4): Macro-F1 y recall por clase, Recall por herramienta de ataque, Informe report_comparison*.md, Super-paquetes (>1514 B por offloads)

### Community 31 - "README y estado del proyecto"
Cohesion: 0.29
Nodes (6): README: NIDS con deep learning, Estado: Fase 1 cerrada, graphify-out (grafo de conocimiento), Macro-F1, NIDS (Network Intrusion Detection System), Puesta en marcha

### Community 32 - "CLI del detector en vivo"
Cohesion: 0.29
Nodes (6): main(), _parse_agg_class(), test_cli_agg_class_parsing(), test_cli_aggregation_flags(), test_cli_rejects_invalid_aggregation(), test_cli_runs_on_pcap_and_prints_stats()

## Knowledge Gaps
- **49 isolated node(s):** `nids`, `NIDS (Network Intrusion Detection System)`, `nfstream`, `Clases Benigno, PortScan, DoS, DDoS, FuerzaBruta`, `graphify-out (grafo de conocimiento)` (+44 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 202 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **2 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `AlertAggregator` connect `Agregador de alertas` to `Configuración de agregación`, `Captura en vivo (nfstream)`, `Calendario y etiquetas de CIC-IDS2017`, `Formato y niveles de alerta`?**
  _High betweenness centrality (0.107) - this node is a cross-community bridge._
- **Are the 35 inferred relationships involving `AlertAggregator` (e.g. with `Alerta agregada (20 flujos/60 s; 3 orígenes a un destino)` and `Task 4: Alert Aggregation`) actually correct?**
  _`AlertAggregator` has 35 INFERRED edges - model-reasoned connections that need verification._
- **What connects `nids`, `NIDS (Network Intrusion Detection System)`, `nfstream` to the rest of the system?**
  _49 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Construcción del dataset (nfstream + parquet)` be split into smaller, more focused modules?**
  _Cohesion score 0.05030643513789581 - nodes in this community are weakly interconnected._
- **Why does `Validación en vivo del NIDS (runbook)` connect `Runbook de validación en vivo` to `Configuración de agregación`, `Guía del dataset CIC-IDS2017`, `Fase 1c: latencia y modelo recomendado`, `Limitaciones conocidas y Fase 2`, `Ataques del laboratorio`, `Formato y niveles de alerta`, `README y estado del proyecto`?**
  _High betweenness centrality (0.092) - this node is a cross-community bridge._
- **Are the 2 inferred relationships involving `feature_columns()` (e.g. with `Task 1: Project and Environment` and `_ps_day()`) actually correct?**
  _`feature_columns()` has 2 INFERRED edges - model-reasoned connections that need verification._
- **Should `Agregador de alertas` be split into smaller, more focused modules?**
  _Cohesion score 0.07927565392354124 - nodes in this community are weakly interconnected._