# NIDS: detector de intrusiones en red con deep learning

Proyecto de la asignatura de deep learning. Un NIDS (*Network Intrusion Detection System*, sistema de detección de intrusiones en red) vigila el tráfico de una red y avisa cuando ve un ataque.

El PC hace de punto de acceso Wi-Fi y de router para una pequeña red de laboratorio (`br-nids`, `192.168.50.0/24`). El programa captura el tráfico que pasa por esa red y lo agrupa en flujos (conversaciones entre dos equipos) con [nfstream](https://www.nfstream.org/). Después clasifica cada flujo con una red neuronal de PyTorch (un perceptrón multicapa con conexiones residuales, `ResidualMLP`) en cinco clases: `Benigno`, `PortScan`, `DoS`, `DDoS` y `FuerzaBruta`.

Un ataque produce muchos flujos sospechosos en poco tiempo, así que el detector agrupa las alertas de cada flujo y escribe una alerta por ataque (alerta *agregada*) en `alerts.jsonl`, en formato JSONL (una línea JSON por alerta). El detalle por flujo va a `alerts.flows.jsonl`. Los modelos se entrenan con el dataset público CIC-IDS2017, en CPU.

## Cómo funciona

```mermaid
flowchart LR
    A[Captura<br/>br-nids o PCAP] --> B[nfstream<br/>paquetes a flujos]
    B --> C[Filtro<br/>fuera multicast,<br/>broadcast e IGMP]
    C --> D[Modelo<br/>ResidualMLP]
    D --> E[Agregación<br/>N flujos de la misma<br/>clase en una ventana]
    E --> F[Alertas JSONL<br/>alerts.jsonl]
```

En texto: captura → nfstream → filtro → modelo → agregación → alertas. Entre la captura y el modelo hay una cola acotada (de tamaño limitado), para que el detector no se quede sin memoria si el modelo no da abasto. La extracción de flujos es la misma función al entrenar y en vivo (`nids.features`), así el modelo ve en vivo exactamente las mismas medidas que vio al entrenar.

## Estado actual: Fase 2 en curso

La Fase 1 (captura, modelo y alertas) está cerrada; sus resultados están abajo. La Fase 2 añade un panel web para el responsable de seguridad de la red: alertas en tiempo real y estadísticas del tráfico. En este repositorio, la parte de detección de la Fase 2 ya escribe los datos que necesita el panel: todo el tráfico (`traffic.flows.jsonl`), las consultas DNS (`dns.jsonl`) y los dispositivos de la red (`leases.jsonl`), con un formato fijo, el **contrato** ([docs/fase2/contrato.md](docs/fase2/contrato.md)). El backend (Rust y PostgreSQL) y el frontend (Angular) los construyen dos compañeros, cada uno con su guía:

- [docs/fase2/guia-backend.md](docs/fase2/guia-backend.md)
- [docs/fase2/guia-frontend.md](docs/fase2/guia-frontend.md)
- [docs/fase2/guia-git.md](docs/fase2/guia-git.md): ramas, commits y Pull Requests.

Para desarrollar el panel no hace falta el laboratorio: `uv run python -m nids.fakedata --out-dir data/sample` genera datos inventados con el mismo formato.

### Resultados de la Fase 1

Modelo recomendado: `best_cap_lat.pt` (red residual entrenada con `--cap-packet-size --augment-latency`).

La *macro-F1* es la media del F1 de las cinco clases, de modo que todas pesan igual; el F1 combina el *recall* (qué parte de los ataques reales se detecta) y la *precisión* (qué parte de lo que se marca como ataque lo es de verdad). Va de 0 a 1.

| Prueba | Resultado |
|---|---|
| Test de CIC-IDS2017 (macro-F1) | 0,985 |
| Test de CIC-IDS2017 sin super-paquetes, el más parecido al tráfico en vivo (macro-F1) | 0,856 |
| En vivo: escaneo `nmap` contra el PC | Detectado (`PortScan`) |
| En vivo: escaneo `nmap` contra el móvil por Wi-Fi | Detectado (`PortScan`) |
| En vivo: fuerza bruta `hydra` contra SSH | Detectado (`FuerzaBruta`) |
| En vivo: denegación lenta `slowhttptest` | Detectado como ataque, pero la clase sale `FuerzaBruta` en vez de `DoS` |
| En vivo: móvil navegando 15 minutos | 0 falsas alarmas |
| Grabación del móvil `movil.pcap` (23 minutos) | 0 falsas alarmas |

Detalles y cifras por clase en el apartado "Resultados de calibración" de [docs/runbook-live-validation.md](docs/runbook-live-validation.md).

### Fase de rigor

Resultados de la fase de rigor (3 semillas por modelo, CIC-IDS2017; media ± desviación; "ssp" = sin superpaquetes):
- Mejor en general por validación: Random Forest (variante `cap`), val ssp 0,872 ± 0,000, en empate con `base`; test ssp 0,866.
- Red desplegable elegida (requisitos de despliegue: tope de paquete, robustez al retraso y coste en CPU; el detector en vivo solo carga redes; ver la regla de elección en docs/dataset-howto.md, después validación): `residual_mlp` `cap_lat`, val ssp 0,861 ± 0,004; test macro-F1 0,988 ± 0,002, test ssp 0,862 ± 0,004.
- Retraso fijo de la víctima (prueba E1b): con 100-240 ms, la red `cap_lat` detecta el 99 % del PortScan y el RF `cap_lat` el 42 % (igual con 5 y 10 copias aumentadas); sin aumento, las dos caen a alrededor del 1 %. La prueba usa el mismo tipo de cambio que el aumento, así que es optimista para los modelos con aumento; la comprobación de verdad fue la grabación sintética y el vivo.

### Limitaciones conocidas

- **Denegación lenta confundida con fuerza bruta.** `slowhttptest` se detecta como ataque, con el atacante y el objetivo correctos, pero la clase cambia de una sesión a otra entre `FuerzaBruta` y `DoS`. Vistos flujo a flujo, los dos ataques se parecen (muchas conexiones cortas de un equipo contra un servicio), y el modelo solo conoce el DoS lento tal como aparece en CIC-IDS2017. Arreglo previsto para una fase posterior: *ajuste fino* (*fine-tuning*, seguir entrenando el modelo ya entrenado con pocos datos nuevos) con sesiones etiquetadas de nuestro laboratorio, separando sesiones de entrenamiento y de evaluación.
- **Inundación SYN (`hping3`) sale como `PortScan`.** CIC-IDS2017 no tiene inundaciones SYN, así que el modelo la asigna a la clase más parecida.
- **Pocos ejemplos de `PortScan` en entrenamiento.** Entre entrenamiento y prueba se deja un hueco de 120 segundos para que no se parezcan demasiado. `nmap` genera miles de flujos por segundo, así que ese hueco se come casi todo el escaneo que debía ir a entrenamiento (390 flujos de 160.387). La detección no sufre (recall 0,998), pero queda pendiente ajustar el hueco.
- **Diferencias entre CIC-IDS2017 y nuestra red.** El dataset se grabó en otra red y con otro hardware: tiene "super-paquetes" (varios paquetes unidos por la tarjeta de red) y víctimas por cable que contestan en 0 ms. Los modelos `_cap` y `_lat` compensan parte de esto, pero el modelo puede acertar menos en vivo que en el test.

La lista completa está en el apartado "Limitaciones" de [docs/runbook-live-validation.md](docs/runbook-live-validation.md) y en "Limitaciones conocidas de las etiquetas" de [docs/dataset-howto.md](docs/dataset-howto.md).

## Requisitos

- Linux (probado en Arch con zsh).
- [uv](https://docs.astral.sh/uv/) y Python 3.13 (uv lo instala si falta).
- Para la prueba en vivo: una tarjeta Wi-Fi que admita el modo punto de acceso (AP), `hostapd`, `dnsmasq`, `nft` y las herramientas de ataque de la guía de validación.
- Unos 50 GB libres para el dataset (43 GB de PCAP más los ficheros procesados).
- No hace falta GPU: todo se entrena en CPU.

## Puesta en marcha

**Los datos y los modelos entrenados no están en el repositorio.** `data/raw/`, `data/processed/` y `artifacts/` están en `.gitignore`. Cada uno tiene que descargar el dataset y entrenar su propio modelo.

1. Instalar dependencias y pasar los tests:

   ```bash
   uv sync
   uv run pytest
   ```

2. Descargar y preparar el dataset: sigue [docs/dataset-howto.md](docs/dataset-howto.md). Resumen: descargar los PCAP de CIC-IDS2017 a `data/raw/` y construir cada día con `uv run python -m nids.dataset build --day <día>`.

3. Entrenar el modelo recomendado:

   ```bash
   uv run python -m nids.train --cap-packet-size --augment-latency
   ```

   Deja `best_cap_lat.pt` y `report_comparison_cap_lat.md` en `artifacts/`. `--cap-packet-size` limita las medidas de tamaño de paquete a 1514 bytes, porque el dataset tiene super-paquetes que en vivo no aparecen. `--augment-latency` es un *aumento de datos* (modificar los ejemplos de entrenamiento para que el modelo vea variantes que el dataset no tiene): suma a los flujos un retraso de red simulado al azar, de 0,1 a 300 ms, para que el modelo detecte también ataques contra equipos que tardan en contestar, como un móvil por Wi-Fi. Si falta memoria, añade `--max-rows-per-class 300000`. Las variantes anteriores (`uv run python -m nids.train` y `--cap-packet-size` solo) siguen disponibles para comparar; ver el apartado "Entrenar" de la guía del dataset.

4. Probar en vivo (necesita `sudo` porque captura de una interfaz):

   ```bash
   sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --alerts alerts.jsonl
   ```

   También acepta un PCAP como fuente, sin `sudo`: `uv run python -m nids.live --source grabacion.pcap --model artifacts/best_cap_lat.pt --alerts /tmp/alerts.jsonl`. La alerta agregada salta con 20 flujos de la misma clase en 60 segundos; la fuerza bruta, con 10 flujos en 120 segundos contra el mismo equipo (`--agg-class FuerzaBruta=VENTANA:FLUJOS` para cambiarlo).

   Para el panel de la Fase 2, en vez de `--alerts` se usa `--out-dir data/live`, que escribe los cuatro ficheros del detector con los nombres del contrato, y en otra terminal se arranca el colector de DNS y DHCP, `sudo .venv/bin/python -m nids.collect --out-dir data/live`.

   La guía completa (levantar la red, abrir el cortafuegos, crear el atacante, lanzar los ataques y leer las alertas) está en [docs/runbook-live-validation.md](docs/runbook-live-validation.md).

## Mapa del repositorio

| Ruta | Qué contiene |
|---|---|
| `src/nids/config.py` | Configuración única: timeouts de nfstream, columnas de *features* y clases. |
| `src/nids/features.py` | Extracción de flujos con nfstream (`extract_flows`, `iter_flows`), la misma para entrenar y en vivo. |
| `src/nids/labeling.py` | Etiquetado de los flujos de CIC-IDS2017 según la tabla de horarios de ataques. |
| `src/nids/dataset.py` | Construcción de cada día del dataset (PCAP a parquet) y separación temporal entre entrenamiento y prueba. |
| `src/nids/models.py` | Modelos: Random Forest (línea base) y redes de PyTorch (`ResidualMLP`, CNN 1D y, para comparar, `FTTransformer`). |
| `src/nids/train.py` | Entrena y compara los modelos; guarda el mejor y los informes en `artifacts/`. |
| `src/nids/evaluate.py` | Métricas comunes: macro-F1 y recall por clase. |
| `src/nids/explore.py` | Exploración del dataset: tablas y gráficas por clase y día (grupo opcional `explore`). |
| `src/nids/explain.py` | Interpretabilidad con *gradientes integrados* (cuánto aporta cada medida a la decisión del modelo): `python -m nids.explain --model artifacts/best_cap_lat.pt`. |
| `src/nids/results.py` | Junta las corridas con varias semillas y escribe `resultados.md`, `resumen.csv` y figuras: `python -m nids.results --runs artifacts/runs --out resultados`. Ver "Entrenar" en la guía del dataset. |
| `notebooks/explorar_dataset.ipynb` | Notebook de exploración del dataset. Ábrelo con `uv run --group explore jupyter lab notebooks/explorar_dataset.ipynb`. |
| `src/nids/live.py` | Detector en vivo: nfstream, cola acotada, clasificador y alertas. Con `--out-dir` escribe también todo el tráfico. |
| `src/nids/aggregate.py` | Agregación de alertas por flujo en alertas de ataque, con `alert_id` y `flow_ids`. |
| `src/nids/alerts.py` | Escritura de alertas en JSONL. |
| `src/nids/traffic.py` | Convierte cada flujo de nfstream en una línea de `traffic.flows.jsonl`. |
| `src/nids/collect.py` | Colector: lee el registro DNS y las concesiones DHCP de `dnsmasq` y escribe `dns.jsonl` y `leases.jsonl`. |
| `src/nids/contract.py` | Validación de los ficheros contra el contrato (`python -m nids.contract check DIR`). |
| `src/nids/fakedata/` | Generador de datos de prueba inventados con el formato del contrato. |
| `src/nids/timefmt.py` | Formato común de las horas (ISO 8601 en UTC con milisegundos). |
| `contract/v1/` | El contrato: un JSON Schema por fichero y ejemplos pequeños en `examples/`. Frontera entre la detección y el backend. |
| `backend/` | Backend del panel (Rust). De momento, solo su README. |
| `frontend/` | Frontend del panel (Angular). De momento, solo su README. |
| `docker-compose.yml`, `.env.example` | PostgreSQL 17 para desarrollo (solo en `127.0.0.1`) y variables de entorno de ejemplo. |
| `docs/fase2/` | Contrato y guías de backend, frontend y git. |
| `tests/` | Tests con pytest, un fichero por módulo (`test_<módulo>.py`), más los de los scripts de red. |
| `scripts/net-up.sh`, `scripts/net-down.sh` | Montan y desmontan la red del laboratorio (AP Wi-Fi, bridge, DHCP, NAT). |
| `scripts/attacker-ns.sh` | Crea y borra el namespace `atk`, el "atacante" dentro del propio PC. |
| `data/attack_schedule.yaml` | Horarios de los ataques de CIC-IDS2017, usados para etiquetar y para separar entrenamiento y prueba. |
| [`docs/informe-proyecto.md`](docs/informe-proyecto.md) | Informe técnico completo del proyecto (seguridad, datos, modelos, resultados y validación en vivo), con sus figuras en `docs/informe/figuras/`. También en PDF: [`docs/informe-proyecto.pdf`](docs/informe-proyecto.pdf), que se regenera con `scripts/informe-pdf/` (ver su `LEEME.md`). |
| [`docs/presentacion/presentacion-nids.pdf`](docs/presentacion/presentacion-nids.pdf) | Diapositivas de la exposición (24, en dos partes: seguridad y deep learning). El original editable es `presentacion-nids.pen` (pen.dev), con sus imágenes en `docs/presentacion/images/`. |
| `docs/dataset-howto.md` | Guía para descargar y preparar el dataset y entrenar. |
| `docs/runbook-live-validation.md` | Guía de la prueba en vivo, resultados y limitaciones. |
| `docs/references/` | Notas sobre los horarios de CIC-IDS2017. |
| `docs/superpowers/specs/` | Diseños aprobados: el de la Fase 1 y el de la Fase 2. Son la autoridad final: si algo choca con ellos, gana el diseño. |
| `docs/superpowers/plans/` | Planes de implementación de la Fase 1, de sus revisiones 1b y 1c y de la Fase 2, tarea a tarea. |
| `AGENTS.md` | Reglas de trabajo para asistentes de IA. |

## Seguridad

Los scripts de red (`scripts/net-up.sh`, `scripts/net-down.sh`, `scripts/attacker-ns.sh`) cambian la configuración de red del PC: ponen la tarjeta Wi-Fi en modo AP, crean un bridge y añaden reglas `nft` en la tabla `inet nids`. Ejecútalos primero con `--dry-run`, que muestra lo que harían sin cambiar nada, y revisa la salida antes de lanzarlos con `sudo`. `scripts/net-down.sh` deshace todo lo que hizo `net-up.sh`.

`scripts/net-up.sh` también activa el registro de consultas DNS de `dnsmasq` y redirige a `dnsmasq` el DNS sin cifrar (puerto 53) de los dispositivos del laboratorio. Ese registro y `traffic.flows.jsonl` guardan la actividad de quien se conecte a la red del laboratorio: avisa a esas personas. Esos datos van a `data/live/`, que no se sube nunca a git.

Los ataques de prueba (`nmap`, `hping3`, `hydra`, `slowhttptest`) se lanzan solo desde el namespace `atk` y solo contra equipos propios (tu PC y tu móvil). Nunca contra equipos de terceros ni de Internet.

## Contexto para asistentes de IA

Si trabajas con un asistente de IA en este repositorio, empieza por aquí:

- `AGENTS.md` tiene las reglas de trabajo: seguridad, reglas técnicas y convenciones.
- `graphify-out/` contiene un grafo de conocimiento del proyecto (qué módulos, funciones y documentos hay y cómo se relacionan):
  - `graphify-out/GRAPH_REPORT.md`: resumen del grafo.
  - `graphify-out/graph.json`: el grafo, para hacer consultas.
  - `graphify-out/graph.html`: para explorarlo en el navegador.

Un asistente debería leer primero `AGENTS.md`, los diseños (`docs/superpowers/specs/2026-11-30-nids-capture-and-model-design.md` y, para el panel, `docs/superpowers/specs/2026-12-03-nids-phase2-design.md`) y `graphify-out/GRAPH_REPORT.md`.

Para consultar el grafo, desde la raíz del repositorio:

```bash
uv tool install graphifyy
graphify query "<pregunta>"
```

Después de cambiar el código, vuelve a generar el grafo con `graphify update .`.

## Licencia

Licencia: pendiente de decidir por el equipo.
