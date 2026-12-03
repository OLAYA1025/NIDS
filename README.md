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

## Estado actual: Fase 1 cerrada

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

### Limitaciones conocidas

- **Denegación lenta confundida con fuerza bruta.** `slowhttptest` se detecta como ataque, con el atacante y el objetivo correctos, pero la clase cambia de una sesión a otra entre `FuerzaBruta` y `DoS`. Vistos flujo a flujo, los dos ataques se parecen (muchas conexiones cortas de un equipo contra un servicio), y el modelo solo conoce el DoS lento tal como aparece en CIC-IDS2017. Arreglo previsto para la Fase 2: *ajuste fino* (*fine-tuning*, seguir entrenando el modelo ya entrenado con pocos datos nuevos) con sesiones etiquetadas de nuestro laboratorio, separando sesiones de entrenamiento y de evaluación.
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

   La guía completa (levantar la red, abrir el cortafuegos, crear el atacante, lanzar los ataques y leer las alertas) está en [docs/runbook-live-validation.md](docs/runbook-live-validation.md).

## Mapa del repositorio

| Ruta | Qué contiene |
|---|---|
| `src/nids/config.py` | Configuración única: timeouts de nfstream, columnas de *features* y clases. |
| `src/nids/features.py` | Extracción de flujos con nfstream (`extract_flows`, `iter_flows`), la misma para entrenar y en vivo. |
| `src/nids/labeling.py` | Etiquetado de los flujos de CIC-IDS2017 según la tabla de horarios de ataques. |
| `src/nids/dataset.py` | Construcción de cada día del dataset (PCAP a parquet) y separación temporal entre entrenamiento y prueba. |
| `src/nids/models.py` | Modelos: Random Forest (línea base) y redes de PyTorch (`ResidualMLP`, CNN 1D). |
| `src/nids/train.py` | Entrena y compara los modelos; guarda el mejor y los informes en `artifacts/`. |
| `src/nids/evaluate.py` | Métricas comunes: macro-F1 y recall por clase. |
| `src/nids/live.py` | Detector en vivo: nfstream, cola acotada, clasificador y alertas. |
| `src/nids/aggregate.py` | Agregación de alertas por flujo en alertas de ataque. |
| `src/nids/alerts.py` | Escritura de alertas en JSONL. |
| `tests/` | Tests con pytest, un fichero por módulo (`test_<módulo>.py`), más los de los scripts de red. |
| `scripts/net-up.sh`, `scripts/net-down.sh` | Montan y desmontan la red del laboratorio (AP Wi-Fi, bridge, DHCP, NAT). |
| `scripts/attacker-ns.sh` | Crea y borra el namespace `atk`, el "atacante" dentro del propio PC. |
| `data/attack_schedule.yaml` | Horarios de los ataques de CIC-IDS2017, usados para etiquetar y para separar entrenamiento y prueba. |
| `docs/dataset-howto.md` | Guía para descargar y preparar el dataset y entrenar. |
| `docs/runbook-live-validation.md` | Guía de la prueba en vivo, resultados y limitaciones. |
| `docs/references/` | Notas sobre los horarios de CIC-IDS2017. |
| `docs/superpowers/specs/` | Diseño aprobado del proyecto. Es la autoridad final: si algo choca con él, gana el diseño. |
| `docs/superpowers/plans/` | Planes de implementación de la Fase 1 y de sus revisiones 1b y 1c, tarea a tarea. |
| `AGENTS.md` | Reglas de trabajo para asistentes de IA. |

## Seguridad

Los scripts de red (`scripts/net-up.sh`, `scripts/net-down.sh`, `scripts/attacker-ns.sh`) cambian la configuración de red del PC: ponen la tarjeta Wi-Fi en modo AP, crean un bridge y añaden reglas `nft` en la tabla `inet nids`. Ejecútalos primero con `--dry-run`, que muestra lo que harían sin cambiar nada, y revisa la salida antes de lanzarlos con `sudo`. `scripts/net-down.sh` deshace todo lo que hizo `net-up.sh`.

Los ataques de prueba (`nmap`, `hping3`, `hydra`, `slowhttptest`) se lanzan solo desde el namespace `atk` y solo contra equipos propios (tu PC y tu móvil). Nunca contra equipos de terceros ni de Internet.

## Contexto para asistentes de IA

Si trabajas con un asistente de IA en este repositorio, empieza por aquí:

- `AGENTS.md` tiene las reglas de trabajo: seguridad, reglas técnicas y convenciones.
- `graphify-out/` contiene un grafo de conocimiento del proyecto (qué módulos, funciones y documentos hay y cómo se relacionan):
  - `graphify-out/GRAPH_REPORT.md`: resumen del grafo.
  - `graphify-out/graph.json`: el grafo, para hacer consultas.
  - `graphify-out/graph.html`: para explorarlo en el navegador.

Un asistente debería leer primero `AGENTS.md`, el diseño (`docs/superpowers/specs/2026-11-30-nids-capture-and-model-design.md`) y `graphify-out/GRAPH_REPORT.md`.

Para consultar el grafo, desde la raíz del repositorio:

```bash
uv tool install graphifyy
graphify query "<pregunta>"
```

Después de cambiar el código, vuelve a generar el grafo con `graphify update .`.

## Licencia

Licencia: pendiente de decidir por el equipo.
