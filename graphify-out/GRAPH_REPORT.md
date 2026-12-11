# Graph Report - NIDS  (2026-12-10)

## Corpus Check
- 71 files · ~91,857 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 1403 nodes · 3152 edges · 66 communities (62 shown, 4 thin omitted)
- Extraction: 88% EXTRACTED · 12% INFERRED · 0% AMBIGUOUS · INFERRED: 379 edges (avg confidence: 0.89)
- Token cost: 0 input · 0 output

## Community Hubs (Navigation)
- Agregador de alertas
- Colector DNS y DHCP
- Validación del contrato
- Tests de scripts y espacio de trabajo
- Páginas y API del panel
- Configuración Angular (angular.json)
- Línea base Random Forest
- Extracción de flujos (nfstream)
- Columnas de features y preprocesado
- Tests de fakedata y horas
- Etiquetado CIC-IDS2017
- Motor de fakedata (sucesos)
- Dependencias npm del panel
- Elementos comunes del panel
- Backend: auth, enriquecimiento y tablas
- Carga y separación del dataset
- Arranque y rutas Angular
- Ficheros del contrato v1
- Pipeline en vivo (run_live)
- CLI de fakedata
- Escritura de salida de fakedata
- Guía de agentes y entorno
- Modelos y tope de paquetes
- Construcción del dataset (parquet)
- Plan Fase 2 y arranque con datos de prueba
- Scripts de red AP/router
- Entrega del frontend (handoff)
- Clasificación y orientación
- Calendario de ataques CIC-IDS2017
- Arquitecturas ResidualMLP y CNN1D
- Plantillas y rutas del panel
- Separación train/validación
- Docker Compose PostgreSQL
- Página Alertas (Alerts)
- Tests del pipeline en vivo
- Contrato de datos y salvedades
- Plan Fase 1 y cola acotada
- Escritor de alertas
- Utilidades de tiempo de fakedata
- Guía de git y seguridad del frontend
- Módulos alerts y live
- PCAP sintéticos de tests
- Ventanas de etiquetado
- Aumento de datos (latencia y tope)
- Limitaciones y ataques de prueba
- Plan Fase 1b (agregación y alcance)
- Plan Fase 1c (orientación y umbrales)
- Configuración única (config.py)
- Reglas técnicas del proyecto
- Laboratorio: namespace atk y AP
- Tipos de datos de alertas demo
- Catálogo de fakedata
- Documentos que mandan
- Script del namespace atacante
- Dataset CIC-IDS2017 y PCAP
- Esquema de attack_schedule.yaml
- Validación en vivo y falsas alarmas
- Artefacto v2 y aumento de latencia
- Extracción idéntica train/vivo
- Ritmo diario de fakedata
- Separación por herramienta de ataque
- Página Destinos
- Scripts npm
- Fixtures de tests en vivo
- Concepto de flujo
- Paquete nids (pyproject)

## God Nodes (most connected - your core abstractions)
1. `Diseño Fase 2` - 77 edges
2. `AlertAggregator` - 64 edges
3. `Guía del frontend` - 44 edges
4. `_feed()` - 37 edges
5. `feature_columns()` - 34 edges
6. `_flow()` - 34 edges
7. `run()` - 34 edges
8. `Engine` - 33 edges
9. `label_flows()` - 28 edges
10. `run_live()` - 27 edges

## Surprising Connections (you probably didn't know these)
- `Task 1: Split per Attack Tool` --references--> `AttackWindow`  [INFERRED]
  docs/superpowers/plans/2026-12-01-nids-phase1b.md → src/nids/labeling.py
- `Task 7: Deep Learning Classifiers` --references--> `Artifact`  [INFERRED]
  docs/superpowers/plans/2026-11-30-nids-phase1.md → src/nids/models.py
- `Task 7: Deep Learning Classifiers` --references--> `load_artifact()`  [INFERRED]
  docs/superpowers/plans/2026-11-30-nids-phase1.md → src/nids/models.py
- `Task 3: Packet-Size Cap and Artifact v2` --references--> `load_artifact()`  [INFERRED]
  docs/superpowers/plans/2026-12-01-nids-phase1b.md → src/nids/models.py
- `Task 1: Split per Attack Tool` --references--> `attack_names()`  [INFERRED]
  docs/superpowers/plans/2026-12-01-nids-phase1b.md → src/nids/labeling.py

## Import Cycles
- 2-file cycle: `src/nids/fakedata/__init__.py -> src/nids/fakedata/engine.py -> src/nids/fakedata/__init__.py`
- 2-file cycle: `src/nids/live.py -> src/nids/traffic.py -> src/nids/live.py`

## Hyperedges (group relationships)
- **Training Pipeline (extract, label, split, train, evaluate)** — docs_superpowers_plans_2026_11_30_nids_phase1_task3_flow_extraction, docs_superpowers_plans_2026_11_30_nids_phase1_task4_labeling, docs_superpowers_plans_2026_11_30_nids_phase1_task5_dataset_split, docs_superpowers_plans_2026_11_30_nids_phase1_task6_rf_eval, docs_superpowers_plans_2026_11_30_nids_phase1_task7_dl_classifiers [EXTRACTED 1.00]
- **Live Alert Post-processing (orientation, aggregation, per-class thresholds)** — docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_ephemeral_port_orientation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_alert_aggregation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_per_class_aggregation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_confidence_threshold [INFERRED 0.75]
- **Train/Live Domain-Shift Fixes across Phases** — docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_reprocess_pcaps_with_nfstream, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_packet_size_cap, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_latency_augmentation, docs_superpowers_specs_2026_11_30_nids_capture_and_model_design_scope_filter [INFERRED 0.85]
- **Productores y consumidor de los ficheros del contrato** — src_nids_live, src_nids_collect, agents_data_live, agents_contrato_fase2, src_nids_contract, backend_readme_backend_panel [INFERRED 0.85]
- **Compensación de diferencias entre CIC-IDS2017 y la red real** — docs_dataset_howto_super_paquetes, docs_dataset_howto_cap_packet_size, docs_dataset_howto_augment_latency, docs_runbook_live_validation_offloads, readme_best_cap_lat_pt, docs_dataset_howto_test_sin_super_paquetes [INFERRED 0.85]
- **Pipeline de entrenamiento (PCAP→etiquetado→split→train)** — docs_dataset_howto_pcap_por_dia, src_nids_dataset, src_nids_labeling, data_attack_schedule, docs_dataset_howto_load_splits, src_nids_train [INFERRED 0.85]
- **Seis páginas del panel frontend** — docs_fase2_guia_frontend_pagina_login, docs_fase2_guia_frontend_pagina_resumen, docs_fase2_guia_frontend_pagina_alertas, docs_fase2_guia_frontend_pagina_trafico, docs_fase2_guia_frontend_pagina_destinos, docs_fase2_guia_frontend_pagina_dispositivos, docs_superpowers_specs_2026_12_03_nids_phase2_design_fe_elementos_comunes [EXTRACTED 1.00]
- **Flujo de datos detección → ficheros → backend → frontend** — docs_superpowers_specs_2026_12_03_nids_phase2_design_nids_live_out_dir, docs_superpowers_specs_2026_12_03_nids_phase2_design_nids_collect, docs_superpowers_specs_2026_12_03_nids_phase2_design_directorio_de_datos, docs_superpowers_specs_2026_12_03_nids_phase2_design_ingesta, docs_superpowers_specs_2026_12_03_nids_phase2_design_postgresql, docs_fase2_guia_backend_endpoints, docs_superpowers_specs_2026_12_03_nids_phase2_design_frontend_angular [EXTRACTED 1.00]
- **Alertas en tiempo real (SSE → contador y lista en directo)** — docs_fase2_guia_backend_sse, docs_fase2_guia_frontend_eventsource_sse, docs_fase2_guia_frontend_contador_alertas_nuevas, docs_fase2_guia_frontend_pagina_resumen, docs_fase2_guia_frontend_pagina_alertas [INFERRED 0.85]
- **Flujo de revisión de alertas (tabla → detalle → clasificación/notas → exportación)** — frontend_src_app_features_alerts_alerts_alerts_table, frontend_src_app_features_alerts_alerts_detail_drawer, frontend_src_app_features_alerts_alerts_operator_classification, frontend_src_app_features_alerts_alerts_notes_history, frontend_src_app_features_alerts_alerts_export_jsonl [EXTRACTED 1.00]
- **Cadena de arranque y enrutado (index → App → MainLayout → vistas)** — frontend_src_index_index_html, frontend_src_app_app_router_outlet, frontend_src_app_layout_main_layout_main_layout_template, frontend_src_app_layout_main_layout_main_layout_router_outlet, frontend_src_app_features_alerts_alerts_template [INFERRED 0.75]
- **Integración con backend pendiente** — frontend_docs_frontend_handoff_puntos_integracion, frontend_readme_api_alerts_endpoints, frontend_src_app_layout_main_layout_main_layout_backend_notice, frontend_src_app_features_login_login_template, frontend_docs_frontend_handoff_instruccion_ia_backend [INFERRED 0.85]

## Communities (66 total, 4 thin omitted)

### Community 0 - "Agregador de alertas"
Cohesion: 0.06
Nodes (52): AlertAggregator, _label(), replay_aggregation(), _ts_ms(), _Window, _feed(), _flow(), _idflow() (+44 more)

### Community 1 - "Colector DNS y DHCP"
Cohesion: 0.06
Nodes (35): diff_leases(), DnsAssembler, DnsEvent, _is_ip(), Lease, _lease_record(), _line_time(), _local_now() (+27 more)

### Community 2 - "Validación del contrato"
Cohesion: 0.06
Nodes (32): Contadores de salida (flows, alerts, dropped, out_of_scope), _check(), load_schema(), main(), _parser(), validate_file(), validate_record(), _validator() (+24 more)

### Community 3 - "Tests de scripts y espacio de trabajo"
Cohesion: 0.07
Nodes (40): _nids_table_block(), run(), test_attacker_ns_down_dry_run_idempotent(), test_attacker_ns_down_refuses_without_root_in_real_mode(), test_attacker_ns_dry_run_disables_offloads_on_both_veth_ends(), test_attacker_ns_dry_run_lists_veth_and_namespace(), test_attacker_ns_failed_step_runs_rollback(), test_attacker_ns_offload_failure_warns_and_does_not_rollback() (+32 more)

### Community 4 - "Páginas y API del panel"
Cohesion: 0.11
Nodes (37): Endpoints /api/v1, Definición de pico, SSE /api/v1/stream (alert.created, alert.updated), Exportar en JSONL, Fabricante 'aleatoria' / 'desconocido', Página 2: Alertas, Página 5: Dispositivos, Página 0: Inicio de sesión (+29 more)

### Community 5 - "Configuración Angular (angular.json)"
Cohesion: 0.05
Nodes (41): build, serve, test, builder, configurations, defaultConfiguration, options, cli (+33 more)

### Community 6 - "Línea base Random Forest"
Cohesion: 0.07
Nodes (21): Artefactos de entrenamiento (report_comparison*, best*.pt), --max-rows-per-class, Task 6: Random Forest Baseline and Evaluation, Random Forest Baseline, evaluate(), format_report(), recall_by_group(), _row() (+13 more)

### Community 7 - "Extracción de flujos (nfstream)"
Cohesion: 0.08
Nodes (19): Task 3: Flow Extraction (training and live), extract_flows(), in_scope(), iter_flow_frames(), iter_flows(), _streamer(), to_feature_matrix(), test_build_day_writes_parquet_with_label_column() (+11 more)

### Community 8 - "Columnas de features y preprocesado"
Cohesion: 0.13
Nodes (27): feature_columns(), augment_latency(), load_artifact(), preprocess(), save_artifact(), _lat_row(), _synthetic_day(), test_artifact_cap_ps_roundtrip_and_applied_in_predict() (+19 more)

### Community 9 - "Tests de fakedata y horas"
Cohesion: 0.08
Nodes (18): _identifiers(), _load(), _ms(), _read(), sample(), test_alert_flow_ids_resolve(), test_alerts_files_are_time_ordered(), test_dns_precedes_connections() (+10 more)

### Community 10 - "Etiquetado CIC-IDS2017"
Cohesion: 0.14
Nodes (30): Task 4: CIC-IDS2017 Labeling, Timezone of Attack Windows (open risk), _as_list(), AttackWindow, label_flows(), load_schedule(), _df(), _local() (+22 more)

### Community 11 - "Motor de fakedata (sucesos)"
Cohesion: 0.16
Nodes (4): FakeDevice, Engine, _leases(), _run_plan_item()

### Community 12 - "Dependencias npm del panel"
Cohesion: 0.09
Nodes (30): dependencies, @angular/compiler@^22.2.0, @angular/core@^22.2.0, @angular/platform-browser@^22.2.0, @angular/router@^22.2.0, rxjs@~7.8.0, tslib@^2.3.0, devDependencies (+22 more)

### Community 13 - "Elementos comunes del panel"
Cohesion: 0.11
Nodes (30): Alerta por flujo, Atacante y objetivo (role origen/destino, peers), Aviso si no llegan datos (/health), Barra de navegación, Botón de salir, Clase (label): PortScan, DoS, DDoS, FuerzaBruta, Componentes standalone y Router, Confianza (0-1, media de flujos; puede mostrarse en %) (+22 more)

### Community 14 - "Backend: auth, enriquecimiento y tablas"
Cohesion: 0.11
Nodes (26): Autenticación (argon2, create-user, cookie HttpOnly SameSite=Strict, 401), Bases externas: DB-IP Lite, MaxMind GeoLite2, IEEE OUI, Wireshark manuf, Casos que la ingesta debe aguantar, Guía del backend, Enriquecimiento (mmdb, OUI, MAC aleatoria bit 0x02), Entidades (tablas) del backend, Ingesta idempotente con ingest_offset, OpenAPI con utoipa en /api/docs (+18 more)

### Community 15 - "Carga y separación del dataset"
Cohesion: 0.18
Nodes (17): load_splits(), temporal_split(), _synthetic(), test_build_day_empty_pcap_writes_empty_file_with_schema(), test_load_splits_applies_scope_filter(), test_load_splits_reads_days_and_adds_day_column(), test_load_splits_with_schedule_adds_attack_columns(), test_load_splits_without_schedule_keeps_old_behavior() (+9 more)

### Community 16 - "Arranque y rutas Angular"
Cohesion: 0.14
Nodes (10): App, appConfig, routes, Devices, Login, Overview, Traffic, index.html (NidsPanel, app-root) (+2 more)

### Community 17 - "Ficheros del contrato v1"
Cohesion: 0.11
Nodes (21): Contrato de datos (docs/fase2/contrato.md), alerts.lowconf.jsonl (baja confianza, ignorado), leases.jsonl (concesiones DHCP), traffic.flows.jsonl (todo el tráfico), Versionado v1 se amplía, nunca se rompe; v2 incompatible, Resúmenes con reparto proporcional por minuto, Quién revisa qué (contract: detección+backend; API: backend+frontend), alerts.lowconf.jsonl (+13 more)

### Community 18 - "Pipeline en vivo (run_live)"
Cohesion: 0.10
Nodes (19): run_live(), traffic_error(), write_traffic(), _jsonl(), _scope_pcap(), test_run_live_calibrated_defaults(), test_run_live_full_queue_drops_and_counts(), slow_classify() (+11 more)

### Community 19 - "CLI de fakedata"
Cohesion: 0.15
Nodes (8): main(), main(), _parser(), local_hour(), main(), _now_ms(), _plan(), _slots()

### Community 20 - "Escritura de salida de fakedata"
Cohesion: 0.14
Nodes (7): Out, check_out_dir(), generate(), _presence(), stream(), _utc_ms(), write_examples()

### Community 21 - "Guía de agentes y entorno"
Cohesion: 0.14
Nodes (18): AGENTS.md (guía de agentes), data/live/ (ficheros del contrato, fuera de git), docker compose PostgreSQL 17, Entorno (uv, Python 3.13, CPU, interfaces de red), graphify-out/GRAPH_REPORT.md, Guía backend (docs/fase2/guia-backend.md), Guía frontend (docs/fase2/guia-frontend.md), Guía git (docs/fase2/guia-git.md) (+10 more)

### Community 22 - "Modelos y tope de paquetes"
Cohesion: 0.15
Nodes (8): cap_packet_sizes(), _class_names(), class_weights(), fit_scaler(), _predict_logits(), _signed_log(), train_model(), test_cap_packet_sizes_caps_only_ps_columns()

### Community 23 - "Construcción del dataset (parquet)"
Cohesion: 0.14
Nodes (12): timezone, build_day(), _fmt_ms(), main(), _parser(), _print_stats(), _schema(), _to_table() (+4 more)

### Community 24 - "Plan Fase 2 y arranque con datos de prueba"
Cohesion: 0.16
Nodes (17): Cómo arrancar con datos de prueba, AlertAggregator.add_linked, parse_leases / diff_leases, DnsAssembler (quiet_ms 2000), Plan de implementación Fase 2, Restricciones globales del plan (rama phase2, sin sudo ni docker up, permisos 0o644, UUID v4), Review Focus (truncado, enfriamiento, fallo de tráfico, fakedata en data/live, leases raros), run_collect (tail con truncado e inodo) (+9 more)

### Community 25 - "Scripts de red AP/router"
Cohesion: 0.19
Nodes (17): Task 2: AP/Router Network Scripts, die(), run(), net-down.sh script, stop_pidfile(), usage(), warn(), die() (+9 more)

### Community 26 - "Entrega del frontend (handoff)"
Cohesion: 0.13
Nodes (21): Datos demo de alertas (alerts-demo.ts), Contrato funcional de alertas (clases, confianza 0..1, role, UTC), Guía de entrega e integración del frontend (V3), Instrucción para IA que conecte el backend, Puntos de integración: servicios en src/app/core/, Semántica role=origen / role=destino, Stack: Angular standalone + TS + SCSS, Router, FormsModule, gráficos SVG/CSS, Endpoints previstos GET /api/v1/alerts, PATCH /alerts/{id}, POST /alerts/{id}/notes (+13 more)

### Community 27 - "Clasificación y orientación"
Cohesion: 0.17
Nodes (12): classify_flow(), classify_rows(), is_swapped(), _make_alert(), orient_endpoints(), _port(), _row(), test_alert_uses_oriented_endpoints() (+4 more)

### Community 28 - "Calendario de ataques CIC-IDS2017"
Cohesion: 0.18
Nodes (15): Attempted Flows (no forward payload) -> Benign, CICFlowMeter v3 Flow Direction Bug, CIC-IDS2017 Attack Schedule Notes, Engelen CNS 2022 Relabelled Update (unread), [S3] Engelen et al. labelling_CSV_flows.py (WTMC2021-Code), [S2] Engelen, Rimmer, Joosen - Troubleshooting an Intrusion Detection Dataset: the CICIDS2017 Case Study (WTMC 2021), Friday: PortScan, DDoS LOIT (Botnet ARES out of scope), Known CIC-IDS2017 Labeling Discrepancies (+7 more)

### Community 29 - "Arquitecturas ResidualMLP y CNN1D"
Cohesion: 0.14
Nodes (9): Task 7: Deep Learning Classifiers, 1D-CNN (CNN1D), Residual Dense Network (ResidualMLP), CNN1D, _ResidualBlock, ResidualMLP, test_train_model_with_augment_is_reproducible(), aug() (+1 more)

### Community 30 - "Plantillas y rutas del panel"
Cohesion: 0.12
Nodes (13): Vistas y rutas: /overview, /alerts, /traffic, /destinations, /devices, router-outlet raíz, Plantilla raíz App (placeholder Angular + router-outlet), Aviso de datos de demostración, Plantilla Login (deshabilitada), Aviso modo de desarrollo (API pendiente), MainLayout, router-outlet de contenido (+5 more)

### Community 31 - "Separación train/validación"
Cohesion: 0.18
Nodes (14): split_train_val(), _benign_day(), _ps_day(), _run_cli(), test_report_has_parity_section(), test_split_train_val_uses_split_group(), test_train_cli_augment_latency_changes_rf_train_only(), test_train_cli_augment_latency_writes_lat_files() (+6 more)

### Community 32 - "Docker Compose PostgreSQL"
Cohesion: 0.11
Nodes (17): environment, healthcheck, image, ports, restart, volumes, POSTGRES_DB, POSTGRES_PASSWORD (+9 more)

### Community 34 - "Tests del pipeline en vivo"
Cohesion: 0.20
Nodes (16): main(), _out_dir_run(), _scan_row(), _tcp_row(), test_alert_flow_ids_point_to_flow_alerts(), test_alert_has_exact_keys_and_types(), test_classify_flow_below_threshold_returns_none(), test_classify_flow_benign_returns_none() (+8 more)

### Community 35 - "Contrato de datos y salvedades"
Cohesion: 0.17
Nodes (15): alerts.flows.jsonl (flujos marcados), alerts.jsonl (alertas agregadas), Lo que hay que saber de los datos (orientación, MACs LAN, trozos de 120 s, retraso, DNS cifrado, campos extra), DNS cifrado (DoT/DoH) no aparece, dns.jsonl (consultas DNS), Contrato de datos v1 (contrato.md), Horas ISO 8601 UTC con milisegundos y Z, Reglas de lectura (append, línea a medias, truncado/sustitución, idempotencia, líneas inválidas, Fase 1 no se ingiere) (+7 more)

### Community 36 - "Plan Fase 1 y cola acotada"
Cohesion: 0.17
Nodes (11): NIDS Fase 1 Implementation Plan (nine tasks), superpowers:subagent-driven-development, Task 8: Alerts and Live Pipeline, Bounded Queue between Extractor and Classifier, Class Weights for Imbalance, Classes: Benigno, PortScan, DoS, DDoS, FuerzaBruta, Confidence Threshold Decision Logic, NIDS Capture and Model Design (Fase 1 spec) (+3 more)

### Community 37 - "Escritor de alertas"
Cohesion: 0.21
Nodes (8): AlertWriter, emit(), test_alert_writer_appends_valid_jsonl(), test_alert_writer_creates_0644(), test_alert_writer_prints_aggregated_alerts(), test_alert_writer_prints_target(), test_alert_writer_uses_class_window(), test_alert_writer_without_echo_prints_nothing()

### Community 38 - "Utilidades de tiempo de fakedata"
Cohesion: 0.18
Nodes (3): _ms(), _valid(), ts_iso()

### Community 39 - "Guía de git y seguridad del frontend"
Cohesion: 0.15
Nodes (13): Seguridad del frontend, Actualizar rama con main (rebase + force-with-lease o merge), Resolver un conflicto, Guía de git, Flujo de tarea: rama → commits → push → Pull Request, Qué no subir nunca (.env, data/, pcap, artifacts, secretos), Dueño: añadir colaboradores y proteger main (1 aprobación, sin bypass), Reglas del equipo en git (+5 more)

### Community 40 - "Módulos alerts y live"
Cohesion: 0.19
Nodes (4): _default_flows(), _default_lowconf(), _parse_agg_class(), _sibling()

### Community 41 - "PCAP sintéticos de tests"
Cohesion: 0.19
Nodes (5): build_tiny_packets(), add(), empty_pcap(), _pkt(), tiny_pcap()

### Community 42 - "Ventanas de etiquetado"
Cohesion: 0.24
Nodes (4): attack_names(), _epoch_ms(), _lookup(), _match_windows()

### Community 43 - "Aumento de datos (latencia y tope)"
Cohesion: 0.26
Nodes (8): Aumento de datos / aleatorización de dominio, Super-paquetes (>1514 B), Aleatorización de dominio (domain randomization), Escaneo sintético con retrasos (best_cap vs best_cap_lat), Resultados de calibración, Modelo recomendado best_cap_lat.pt, Macro-F1, Resultados de la Fase 1

### Community 44 - "Limitaciones y ataques de prueba"
Cohesion: 0.26
Nodes (12): DoS Hulk domina la clase DoS, Ajuste fino con sesiones del laboratorio (previsto), Limitaciones conocidas de las etiquetas, Ataques de prueba (nmap, slowhttptest, hydra, hping3), DNS cifrado (DoT/DoH) no visible, Escaneo de puertos contra el móvil (Fase 1c), Idle timeout de 15 s, Limitaciones (validación en vivo) (+4 more)

### Community 45 - "Plan Fase 1b (agregación y alcance)"
Cohesion: 0.24
Nodes (7): alerts.jsonl / alerts.flows.jsonl / alerts.lowconf.jsonl, NIDS Fase 1b Implementation Plan, Task 2: Scope Filter, Task 4: Alert Aggregation, Task 5: Documentation (runbook, ufw), movil.pcap False-Positive Test Set, ufw DROP Policy Blocking br-nids

### Community 46 - "Plan Fase 1c (orientación y umbrales)"
Cohesion: 0.24
Nodes (7): NIDS Fase 1c Implementation Plan, EPHEMERAL_MIN = 32768, FuerzaBruta Threshold 120 s / 10 flows (default 60 s / 20), Task 2: Alert Orientation and Per-Class Thresholds, Task 3: Documentation (phase 1c), artifacts/best_cap.pt, br-nids sees inter-device traffic (promiscuous)

### Community 47 - "Configuración única (config.py)"
Cohesion: 0.18
Nodes (4): Task 1: Project and Environment, use_dst_port Experiment, test_feature_columns_are_unique_and_not_aliased(), test_feature_columns_exclude_topology()

### Community 48 - "Reglas técnicas del proyecto"
Cohesion: 0.20
Nodes (8): Clases Benigno, PortScan, DoS, DDoS, FuerzaBruta, Filtro de IGMP, multicast y broadcast, nids.dataset.load_splits, Problema del hueco de 120 s con PortScan, Validación 85/15 por tiempo, Tráfico entre clientes Wi-Fi no garantizado, Pipeline captura→nfstream→filtro→modelo→agregación→alertas, ResidualMLP (perceptrón multicapa residual)

### Community 49 - "Laboratorio: namespace atk y AP"
Cohesion: 0.20
Nodes (8): atk Network Namespace (192.168.50.200), Task 9: Live Validation, nmap, hping3, hydra, br-nids Bridge (LAN interface), dnsmasq, hostapd, nft table inet nids (NAT), Subnet 192.168.50.0/24

### Community 50 - "Tipos de datos de alertas demo"
Cohesion: 0.22
Nodes (8): @angular/common@^22.2.0, AlertEvent, AlertLabel, AlertStatus, DemoAlert, DemoFlow, ALERTS_DEMO, @angular/common

### Community 51 - "Catálogo de fakedata"
Cohesion: 0.24
Nodes (3): FakeDomain, FakeMulticast, _domain()

### Community 52 - "Documentos que mandan"
Cohesion: 0.31
Nodes (7): Ledger del orquestador (.superpowers/sdd/), Diseño Fase 1 (2026-11-30 capture-and-model), Plan Fase 1 (2026-11-30), Diseño Fase 2 (2026-12-03 panel), Plan Fase 2 (2026-12-03), Roles y modelos (orquestador, implementador, lector), Fase 1 (captura, modelo y alertas)

### Community 53 - "Script del namespace atacante"
Cohesion: 0.42
Nodes (8): die(), link_exists(), netns_exists(), rollback(), run(), attacker-ns.sh script, usage(), warn()

### Community 54 - "Dataset CIC-IDS2017 y PCAP"
Cohesion: 0.32
Nodes (6): Namespace atacante atk, CIC-IDS2017, Engelen, Rimmer y Joosen, WTMC 2021, Guía del dataset CIC-IDS2017, PCAP por día (lunes, martes, miércoles, viernes), Guía de validación en vivo

### Community 55 - "Esquema de attack_schedule.yaml"
Cohesion: 0.25
Nodes (8): attacks, attacker_ip, date, end, label, name, start, victim_ip

### Community 56 - "Validación en vivo y falsas alarmas"
Cohesion: 0.25
Nodes (7): Docker FORWARD DROP y reglas DOCKER-USER, Prueba de falsas alarmas (móvil 15 min), movil.pcap (prueba reproducible), Tabla de resultados (artifacts/live_results.md), Reglas ufw para br-nids, Umbral de confianza 0,8, lab-ataques.pcap

### Community 57 - "Artefacto v2 y aumento de latencia"
Cohesion: 0.29
Nodes (5): Artifact FORMAT_VERSION 2 (cap_ps, v1 still loads), PS_CAP_BYTES = 1514 (stddev 757), Task 3: Packet-Size Cap and Artifact v2, Task 1: Latency Data Augmentation, Artifact

### Community 58 - "Extracción idéntica train/vivo"
Cohesion: 0.33
Nodes (4): CIC-IDS2017, nfstream, nfstream Idle/Active Timeouts, Super-packets >1514 B in CIC-IDS2017 (offloads)

### Community 60 - "Separación por herramienta de ataque"
Cohesion: 0.33
Nodes (4): Task 5: Dataset and Temporal Split, Recall by Attack Tool (recall_by_attack), split_group = label|attack, Task 1: Split per Attack Tool

### Community 61 - "Página Destinos"
Cohesion: 0.33
Nodes (3): @angular/forms@^22.2.0, Destinations, @angular/forms

### Community 62 - "Scripts npm"
Cohesion: 0.33
Nodes (6): scripts, build, ng, start, test, watch

### Community 63 - "Fixtures de tests en vivo"
Cohesion: 0.33
Nodes (3): artifact(), artifact_path(), tiny_rows()

## Knowledge Gaps
- **54 isolated node(s):** `use_dst_port Experiment`, `<Day>-WorkingHours.pcap Files`, `alerts.jsonl / alerts.flows.jsonl / alerts.lowconf.jsonl`, `Artifact FORMAT_VERSION 2 (cap_ps, v1 still loads)`, `EPHEMERAL_MIN = 32768` (+49 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 378 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **4 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `Diseño Fase 2` connect `Páginas y API del panel` to `Contrato de datos y salvedades`, `Plan Fase 1 y cola acotada`, `Guía de git y seguridad del frontend`, `Elementos comunes del panel`, `Backend: auth, enriquecimiento y tablas`, `Ficheros del contrato v1`, `Plan Fase 2 y arranque con datos de prueba`?**
  _High betweenness centrality (0.119) - this node is a cross-community bridge._
- **Are the 43 inferred relationships involving `AlertAggregator` (e.g. with `Task 4: Alert Aggregation` and `Task 2: Alert Orientation and Per-Class Thresholds`) actually correct?**
  _`AlertAggregator` has 43 INFERRED edges - model-reasoned connections that need verification._
- **What connects `use_dst_port Experiment`, `<Day>-WorkingHours.pcap Files`, `alerts.jsonl / alerts.flows.jsonl / alerts.lowconf.jsonl` to the rest of the system?**
  _54 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Agregador de alertas` be split into smaller, more focused modules?**
  _Cohesion score 0.05906357388316151 - nodes in this community are weakly interconnected._
- **Why does `AlertAggregator` connect `Agregador de alertas` to `Utilidades de tiempo de fakedata`, `Módulos alerts y live`, `Motor de fakedata (sucesos)`, `Plan Fase 1b (agregación y alcance)`, `Plan Fase 1c (orientación y umbrales)`, `Pipeline en vivo (run_live)`?**
  _High betweenness centrality (0.057) - this node is a cross-community bridge._
- **Are the 2 inferred relationships involving `_feed()` (e.g. with `AlertAggregator` and `.add()`) actually correct?**
  _`_feed()` has 2 INFERRED edges - model-reasoned connections that need verification._
- **Should `Colector DNS y DHCP` be split into smaller, more focused modules?**
  _Cohesion score 0.06265984654731457 - nodes in this community are weakly interconnected._