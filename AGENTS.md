# AGENTS.md

Guía para los agentes que trabajan en este repositorio. Léela completa antes de actuar.

> **Si eres el asistente de un compañero del equipo**, empieza por `README.md`, la guía de tu parte (`docs/fase2/guia-backend.md` o `docs/fase2/guia-frontend.md`), el contrato de datos (`docs/fase2/contrato.md`), la forma de trabajar con git (`docs/fase2/guia-git.md`) y `graphify-out/GRAPH_REPORT.md` (resumen del grafo de conocimiento del proyecto). Los diseños que mandan son el de la Fase 2 (`docs/superpowers/specs/2026-12-03-nids-phase2-design.md`, panel) y el de la Fase 1 (`docs/superpowers/specs/2026-11-30-nids-capture-and-model-design.md`, detector). Las reglas de seguridad y las reglas técnicas de este fichero son obligatorias para todos.

## Proyecto

NIDS (sistema de detección de intrusiones en red) para una asignatura de deep learning. El PC actúa de AP y router, captura el tráfico con nfstream, lo clasifica con modelos de PyTorch y escribe alertas en JSONL.

Documentos que mandan, en este orden:

1. `docs/superpowers/specs/2026-11-30-nids-capture-and-model-design.md` (diseño aprobado de la Fase 1, autoridad final para el detector: captura, *features*, modelos y alertas).
2. `docs/superpowers/plans/2026-11-30-nids-phase1.md` (plan de implementación de la Fase 1, nueve tareas).
3. `docs/superpowers/specs/2026-12-03-nids-phase2-design.md` (diseño aprobado de la Fase 2, autoridad final para el panel: contrato de datos, colector, backend, frontend y trabajo en equipo).
4. `docs/superpowers/plans/2026-12-03-nids-phase2.md` (plan de implementación de la Fase 2).

La Fase 1 sigue vigente para el detector. En los temas de la Fase 2 manda el diseño de la Fase 2. Si el plan y el diseño chocan, gana el diseño. Si ninguno responde, decide el orquestador y lo anota en el ledger como `Ruling: ...`.

## Método de trabajo: subagent-driven

Se ejecuta el plan con el skill `superpowers:subagent-driven-development`. Un subagente nuevo implementa cada tarea, otro la revisa antes de pasar a la siguiente y, al final, una revisión de toda la rama.

Reglas del método:

- Una tarea por subagente, sin paralelizar implementadores.
- Cada tarea se entrega con su brief (extraído del plan), un archivo de informe y un paquete de revisión con el diff. Los artefactos se pasan como archivos, no pegados en el prompt.
- El orquestador lleva un ledger en el espacio de trabajo del plan (`.superpowers/sdd/`, ignorado por git). Tras una compactación de contexto, manda el ledger y `git log`.
- Los implementadores no lanzan otros subagentes.
- Ninguna tarea se da por terminada con hallazgos Critical o Important sin resolver.
- Solo se detiene la ejecución ante: una operación irreversible o destructiva, una acción de seguridad, un efecto fuera del repositorio (push, publicación) o un plan tan roto que todo camino es una suposición.

## Roles y modelos (configuración usada durante el desarrollo)

Esta es la configuración con la que se desarrolló la Fase 1. Es orientativa: otros miembros del equipo pueden usar otros modelos, siempre que respeten las reglas de seguridad y técnicas.

| Rol | Modelo | Responsabilidad |
|---|---|---|
| Orquestador y revisor | `claude-opus-5.5` | Lee el plan, despacha tareas, lleva el ledger, resuelve ambigüedades, revisa cada tarea y hace la revisión final de la rama. |
| Implementador | `claude-sonnet-5.5` | Implementa una tarea: tests, código, commits, informe. |
| Lector de documentos | `claude-haiku` (fijar versión al configurarlo) | Lee y resume documentos largos (PDF, páginas de CIC-IDS2017, documentación de librerías) y devuelve extractos breves. No edita código. |

Notas para quien configure la sesión:

- El modelo del orquestador es el de la sesión. Hay que seleccionarlo con `/model` antes de empezar. Las sesiones previas de este proyecto corrieron con `claude-sonnet-5.5`.
- El skill exige indicar el modelo de forma explícita en cada despacho de subagente, porque si se omite hereda el de la sesión. La herramienta de subagentes de esta sesión no tiene un parámetro `model`. Si el entorno tampoco permite fijar el modelo por subagente, la tabla es una política que no se puede hacer cumplir automáticamente, y el orquestador debe dejarlo escrito en el ledger al despachar cada tarea.
- Los revisores deben ser al menos de nivel medio. Las revisiones de correcciones pequeñas pueden usar un nivel más barato. Si una corrección se atasca tras tres rondas, se escala un nivel por encima del implementador.

## Entorno

- Linux, zsh, Python gestionado con `uv` (3.13; si PyTorch no instala, 3.12), sin GPU. Entrenamiento en CPU.
- Interfaces: WAN `enp0s20f0u1u2c2`, AP `wlp0s20f3`, bridge LAN `br-nids`, subred `192.168.50.0/24`.
- El directorio no era un repositorio git al empezar. La Tarea 1 hace `git init`.

## Comandos

```bash
uv sync                                   # instalar dependencias
uv run pytest -v                          # todos los tests
uv run pytest tests/test_features.py -v   # un módulo
uv run python -m nids.dataset build --day tuesday
uv run python -m nids.train                       # -> artifacts/best.pt
uv run python -m nids.train --cap-packet-size     # -> artifacts/best_cap.pt (tope de 1514 B)
uv run python -m nids.train --cap-packet-size --augment-latency   # -> artifacts/best_cap_lat.pt (+ retraso simulado 0,1-300 ms en train)
# Fase rigor (opciones de nids.train: --device auto|cpu|cuda, --lr, --weight-decay, --ablation, --seed; la GPU solo entrena, el detector en vivo sigue en CPU)
uv run python -m nids.train --cap-packet-size --augment-latency --models ft_transformer --seed 0 --out artifacts/runs/cap_lat_ft/s0   # FT-Transformer (comparación, no se despliega)
uv run python -m nids.train --cap-packet-size --augment-latency --models residual_mlp --ablation sin_residual --seed 0 --out artifacts/runs/cap_lat_abl/s0   # una ablación (sin_residual|sin_batchnorm|sin_dropout|sin_pesos)
uv run python -m nids.results --runs artifacts/runs --out resultados   # resultados.md, resumen.csv y figuras; elige por validación; --deploy-variants cap_lat --deploy-models residual_mlp,cnn1d
uv run python -m nids.explain --model artifacts/best_cap.pt --compare artifacts/best_cap_lat.pt --steps 128 --out explicacion   # gradientes integrados (por defecto en la validación)
uv run --group explore jupyter lab notebooks/explorar_dataset.ipynb   # notebook de exploración del dataset
sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --alerts alerts.jsonl   # (captura: necesita root; solo lo ejecuta el usuario)
uv run python -m nids.live --source ~/movil.pcap --model artifacts/best_cap_lat.pt --alerts /tmp/movil-alerts.jsonl   # falsos positivos: 0 alertas agregadas
# nids.live: alerts.jsonl = agregadas; detalle en alerts.flows.jsonl y alerts.lowconf.jsonl; --agg-window 60 --agg-min-flows 20
# FuerzaBruta tiene ajuste propio (120 s / 10 flujos, por origen y destino): --agg-class FuerzaBruta=120:10; --agg-window/--agg-min-flows no le afectan
# modelo recomendado: artifacts/best_cap_lat.pt (fase rigor, semilla 1; pendiente de repetir la validación en vivo); alternativa validada en vivo en la Fase 1: artifacts/best_cap_lat_fase1.pt
sudo scripts/net-up.sh --dry-run --pass <clave>   # solo lo ejecuta el usuario
# Fase 2 (panel): ficheros del contrato en un directorio (docs/fase2/contrato.md)
sudo .venv/bin/python -m nids.live --source br-nids --model artifacts/best_cap_lat.pt --out-dir data/live   # alerts*.jsonl (3) + traffic.flows.jsonl; solo lo ejecuta el usuario
sudo .venv/bin/python -m nids.collect --out-dir data/live   # dns.jsonl y leases.jsonl desde /run/nids (root); solo lo ejecuta el usuario
uv run python -m nids.live --source ~/movil.pcap --model artifacts/best_cap_lat.pt --out-dir /tmp/movil-out   # contrato desde un PCAP, sin sudo
uv run python -m nids.contract check data/live    # valida los ficheros del contrato presentes en DIR
uv run python -m nids.fakedata --out-dir data/sample --days 7 --seed 1   # datos inventados (~125 MB); nunca en data/live
uv run python -m nids.fakedata --out-dir data/sample/directo --live --speed 10   # en directo hasta Ctrl-C; a --speed alto, cada DDoS da una alerta role "destino" y después una "origen" por atacante (con --speed 1, solo "destino")
uv run python -m nids.fakedata examples           # regenera contract/v1/examples/
docker compose up -d                              # PostgreSQL 17 en 127.0.0.1:5432; solo lo ejecuta el usuario
```

## Reglas de seguridad (obligatorias)

- Los agentes no ejecutan `hostapd`, `dnsmasq`, `nft` ni scripts de red en modo real. Escriben los scripts, los prueban con `--dry-run` y los ejecuta el usuario con `sudo`.
- Las reglas `nft` van solo en la tabla `inet nids`. Nunca `flush ruleset`, `iptables` ni cambios en reglas de Docker, libvirt o Tailscale.
- Los scripts de red tienen reversión completa y son idempotentes.
- Los agentes no ejecutan `docker compose up` (cambia las reglas de red de Docker). Lo ejecuta el usuario.
- Los ataques de prueba (nmap, hping3, hydra) solo se lanzan desde el namespace `atk` contra equipos propios del usuario, nunca contra terceros.
- No se descargan ni procesan datasets sin que el usuario haya confirmado la descarga. Los datos van a `data/raw/` y `data/processed/`, fuera de git.
- Ningún dato real del laboratorio (IPs, MACs, dominios, horas de `data/live/` o de las grabaciones) entra en git. `data/live/` y `data/sample/` están fuera de git, y `nids.fakedata` no escribe nunca en `data/live/`.
- No se hace push ni se publica nada sin permiso del usuario.

## Reglas técnicas del proyecto

- La extracción de *features* es una sola función (`nids.features.extract_flows` / `iter_flows`) usada igual para entrenar y en vivo. Los timeouts de nfstream viven solo en `nids/config.py`.
- Las *features* no incluyen IPs, puertos de origen, MACs, ids de flujo ni marcas de tiempo. El puerto de destino es un experimento aparte.
- Clases: `Benigno`, `PortScan`, `DoS`, `DDoS`, `FuerzaBruta`. No hay detección de anomalías ni autoencoder en la Fase 1.
- Separación entrenamiento y prueba temporal por día, con hueco. Nunca aleatoria.
- Se informa macro-F1 y recall por clase. La accuracy sola no vale.
- El artefacto del modelo guarda sus columnas de *features* y falla al cargar si no coinciden con las del extractor.
- La cola entre captura y clasificación es acotada.

## Convenciones

- Código en `src/nids/`, tests en `tests/` con un archivo por módulo, TDD: test que falla, código mínimo, test que pasa, commit.
- Commits pequeños con prefijo `feat:`, `fix:`, `chore:` o `docs:`.
- Respuestas al usuario en español, en lenguaje sencillo. El usuario no tiene experiencia en deep learning, así que se explican los términos técnicos de esa área al introducirlos. Las decisiones técnicas de deep learning las toma el asistente y las justifica.
- Si hace falta algo que solo el usuario puede hacer (ejecutar con `sudo`, descargar datos, conectar un dispositivo), se pide con los pasos exactos y el resultado esperado.
