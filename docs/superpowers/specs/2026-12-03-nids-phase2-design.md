# NIDS Fase 2: datos de red, contrato con el backend y espacio de trabajo del equipo

Fecha: 2026-12-03
Estado: borrador, pendiente de aprobación del usuario
Diseño anterior: `2026-11-30-nids-capture-and-model-design.md` (Fase 1, 1b y 1c). Sus reglas siguen vigentes.

## Intención

La Fase 1 terminó con un detector que funciona en vivo y escribe alertas en JSONL. La Fase 2 añade un panel web para el responsable de seguridad de la red, que verá las alertas en tiempo real y estadísticas del tráfico. El panel lo construyen dos compañeros del equipo: uno el backend y otro el frontend.

Esta fase, en este repositorio, hace la parte del responsable de detección, que es el usuario:

1. Capturar los datos que el panel necesita y hoy no existen: tráfico normal, consultas DNS y dispositivos.
2. Fijar el contrato entre la detección y el backend: qué ficheros, qué campos y qué significan.
3. Generar datos de prueba inventados con el mismo formato, porque el laboratorio solo funciona en el PC del usuario.
4. Dejar listo el espacio de trabajo de los compañeros: carpetas, base de datos, guías de backend y frontend, y forma de trabajar con git.

El backend y el frontend no se implementan en esta fase. Este documento describe lo que deben construir para que sus guías salgan de aquí.

## Objetivos

- Los compañeros pueden empezar el mismo día sin el laboratorio: clonan, levantan PostgreSQL, generan datos de prueba y desarrollan contra ellos.
- El contrato está escrito en un formato que Rust y Python pueden comprobar (JSON Schema), y los tests de Python fallan si el detector lo incumple.
- Cuando el panel esté hecho, en el PC del usuario basta con apuntar el backend a los ficheros reales en vez de a los de prueba.
- El modelo y la extracción de *features* no cambian: mismo `nids.features`, mismos timeouts y mismas columnas.

## No objetivos

- Mejorar el modelo (ajuste fino de la denegación lenta, hueco de `PortScan`, inundación SYN). Queda para una fase posterior.
- Implementar el backend o el frontend.
- Varios usuarios o roles. Hay una sola cuenta.
- Controlar el detector desde el panel. El panel solo muestra lo que pasa.
- Inspección profunda de paquetes (DPI) en nfstream. Los dominios salen del DNS.
- Despliegue en Internet, HTTPS o acceso desde fuera del PC.

## Anti-objetivos

Si pasa algo de esto, la fase ha fallado aunque todo funcione:

- Cualquier cambio en las *features*, los timeouts o el filtro de alcance que haga que el modelo vea en vivo algo distinto a lo del entrenamiento.
- Que tráfico real del usuario (dominios, MACs, horarios de su móvil) acabe en el repositorio, que es público en GitHub.
- Que el detector, que corre como root, dependa de que el backend o la base de datos estén en marcha.
- Que un cambio en las tablas del backend rompa el detector, o al revés, sin que ningún test lo avise.

## Restricciones

- Las reglas de `AGENTS.md`. En particular: los agentes no ejecutan scripts de red en modo real, `nft` solo en `inet nids`, los scripts de red tienen reversión y son idempotentes, no se descargan datos sin permiso y no se hace push sin permiso.
- El repositorio `github.com/OLAYA1025/NIDS` es público.
- El laboratorio (AP, `br-nids`, `dnsmasq`, captura) solo existe en el PC del usuario. La captura necesita `sudo`.
- `net-up.sh` crea `/run/nids/` con `chmod 700`. Los ficheros que escribe el script usan `umask 077`, y los que crea `dnsmasq` (`dnsmasq.leases` y el futuro `dnsmasq.log`) quedan protegidos por el directorio. En la práctica solo root los lee.
- Las bases de geolocalización (país y ASN) y la lista de fabricantes (OUI) son descargas externas. Necesitan el permiso del usuario y no se versionan.

## Decisiones del usuario

| Tema | Decisión |
|---|---|
| Quién usa el panel | El responsable de seguridad de la red. Ve alertas en tiempo real y estadísticas. |
| Estadísticas | Gráfico de tráfico con picos y horas, hosts que más consumen, top de conversaciones (origen ↔ destino), top de destinos externos (países, ASN, dominios) e inventario de dispositivos (IP, MAC, fabricante, hostname, última vez visto, volumen). |
| Acciones sobre alertas | Marcar como revisada o falsa alarma, con nota opcional. |
| Usuarios | Una sola persona con una cuenta. |
| Control del detector | Ninguno. El panel solo muestra. |
| Backend | Rust. Base de datos PostgreSQL. |
| Frontend | Angular (TypeScript). |
| Paso de datos | Opción A: el detector escribe ficheros JSONL y el backend los lee. |
| Historial | Aceptada la propuesta de retención (ver "Retención"). |
| Datos de prueba | Inventados. El tráfico real del usuario solo se usa en local, como referencia de cómo es una captura real. |
| Páginas | Aprobada la estructura de seis páginas (ver "Frontend"). |
| Alcance de esta fase | Solo la parte de detección y el espacio de trabajo. El modelo no se toca. |
| DNS | Redirigir a `dnsmasq` las consultas DNS normales que vayan a otros servidores, para que el top de dominios sea más completo. |

## Alternativas consideradas

### Paso de datos de la detección al backend

- **A. Ficheros JSONL que el backend lee (elegida).** El detector añade líneas y el backend lee las nuevas cada segundo y las guarda en PostgreSQL. Se mantiene la interfaz que ya fijó la Fase 1, los datos de prueba son ficheros iguales y, si el backend se cae, el detector sigue escribiendo. El coste es que el backend debe recordar hasta dónde leyó cada fichero, y añade un retraso de alrededor de 1 s, pequeño frente a los 15 s del *idle timeout*.
- **B. El detector envía cada dato por HTTP.** Es inmediato, pero el detector depende del backend, necesita una cola local y una clave, y los datos de prueba requieren un emisor.
- **C. El detector escribe directamente en PostgreSQL.** Es lo más simple, pero ata el código Python a las tablas del backend y deja credenciales de la base de datos en un proceso root.

### Lenguajes y frameworks

- Backend: la propuesta inicial era Python con FastAPI, que reutiliza `nids.config`, genera documentación automática y no se notaría más lento para una sola persona. El equipo eligió Rust. Consecuencia: el contrato tiene que ser independiente del lenguaje (JSON Schema), y la documentación de la API se genera con una librería (ver "Backend").
- Base de datos: la propuesta inicial era SQLite. El equipo eligió PostgreSQL. Consecuencia: hace falta un servidor, que se levanta con Docker Compose.
- Frontend: la propuesta inicial era React. El usuario eligió Angular.

### Origen de cada estadística

- **Gráfico de tráfico:** sumar los bytes de los flujos de `traffic.flows.jsonl`, repartiendo los de cada flujo de forma proporcional entre los minutos que dura (elegido), frente a los contadores de la interfaz `br-nids` (propuesta inicial, descartada al revisar el diseño). `br-nids` es un *bridge*: el tráfico entre dispositivos de la LAN solo se cuenta en sus contadores mientras la interfaz está en modo promiscuo, y ese modo lo activa la propia captura. Su significado cambiaría según esté o no `nids.live` en marcha. Con el reparto proporcional, el error de los flujos largos queda acotado, porque nfstream los corta cada 120 s. Además, el gráfico usa la misma fuente que el top de hosts y de conversaciones, así que las cifras cuadran entre páginas.
- **Dominios:** registro de consultas de `dnsmasq` (elegido) frente a SNI con DPI en nfstream (descartado: cambia la configuración que comparten entrenamiento y captura en vivo). Para cubrir los dispositivos con un DNS fijo, el usuario eligió redirigir el puerto 53 a `dnsmasq` en vez de aceptar un ranking incompleto.
- **Datos de prueba:** inventados (elegido) frente a anonimizar las grabaciones reales o hacer privado el repositorio.

## Diseño

### Visión general

```
 PC del usuario (laboratorio)                         Cualquier PC del equipo
 ┌───────────────────────────────┐
 │ nids.live (sudo)              │   escribe   ┌────────────────────┐
 │   alertas + tráfico           ├────────────►│ directorio de datos│◄── nids.fakedata
 │ nids.collect (sudo)           │   JSONL     │  (contrato)        │    (datos de prueba)
 │   DNS, DHCP                   ├────────────►└─────────┬──────────┘
 └───────────────────────────────┘                       │ lee líneas nuevas
                                                ┌────────▼─────────┐     ┌──────────────┐
                                                │ backend (Rust)   ├────►│ PostgreSQL   │
                                                │ ingesta + API    │◄────┤ (Docker)     │
                                                └────────┬─────────┘     └──────────────┘
                                                         │ HTTP JSON + SSE
                                                ┌────────▼─────────┐
                                                │ frontend Angular │
                                                └──────────────────┘
```

La frontera entre la detección y el backend es el **directorio de datos**. La detección solo se compromete con el formato de los ficheros y el backend solo con leerlos. Nada más cruza esa frontera.

### Directorio de datos

- Un único directorio con todos los ficheros del contrato, con **nombres fijos** (los de la tabla de abajo). Por defecto `data/live/` en el PC del usuario y `data/sample/` para los datos de prueba. Los dos están fuera de git.
- `nids.live` recibe una opción `--out-dir DIR` que escribe los cuatro ficheros con los nombres del contrato. Las opciones actuales (`--alerts`, `--flows`, `--lowconf`) siguen funcionando para el uso de la Fase 1, pero los ficheros solo cumplen el contrato con `--out-dir`.
- El backend recibe la ruta por la variable de entorno `NIDS_DATA_DIR`.
- Los ficheros solo crecen por el final (*append*). El usuario puede apartarlos entre sesiones, como indica el runbook. El backend debe detectar que un fichero ha sido sustituido o truncado y empezar a leerlo desde el principio sin duplicar datos (ver "Ingesta").
- Los ficheros creados por los procesos con `sudo` deben poder leerlos el usuario y el backend.

### Ficheros del contrato

Todas las horas van en ISO 8601, UTC, con milisegundos y sufijo `Z`, igual que hoy. Cada fichero tiene su JSON Schema en `contract/v1/`. Los campos nuevos siempre se añaden, nunca se quitan ni se renombran. Un cambio incompatible pasa a `contract/v2/` y necesita el visto bueno de detección y backend en el mismo Pull Request.

| Fichero | Lo escribe | Una línea es | Para qué lo usa el panel |
|---|---|---|---|
| `alerts.jsonl` | `nids.live` (existe) | Una alerta agregada, es decir, un ataque. | Alertas, contador de nuevas, tiempo real. |
| `alerts.flows.jsonl` | `nids.live` (existe) | Un flujo marcado como ataque. | Detalle de los flujos de una alerta. |
| `alerts.lowconf.jsonl` | `nids.live` (existe) | Un flujo sospechoso por debajo del umbral. | No se usa en esta fase. Se documenta para que el backend lo ignore. |
| `traffic.flows.jsonl` | `nids.live` (nuevo) | Cada flujo que ve nfstream, benignos incluidos, sin *features*. | Gráfico de tráfico y picos, top de hosts, conversaciones, destinos externos y volumen por dispositivo. |
| `dns.jsonl` | `nids.collect` (nuevo) | Una consulta DNS de un dispositivo, con su respuesta. | Top de dominios y relación dominio ↔ IP externa. |
| `leases.jsonl` | `nids.collect` (nuevo) | Un cambio en las concesiones DHCP (alta, renovación o baja). | Inventario: IP ↔ MAC ↔ hostname. |

#### Cambios en los ficheros que ya existen (solo se añaden campos)

Hoy una alerta agregada no dice qué flujos la forman, y el backend solo podría adivinarlo por IP y horas. Para que esa relación sea exacta:

- Cada flujo recibe un `flow_id` (UUID) al salir de nfstream. El mismo `flow_id` aparece en `traffic.flows.jsonl` y, si el flujo se marca, en `alerts.flows.jsonl` o `alerts.lowconf.jsonl`.
- Cada alerta agregada recibe un `alert_id` (UUID) y la lista `flow_ids` con los flujos de su ventana.
- Tras emitir una alerta, su clave (atacante y clase, u objetivo y clase) entra en enfriamiento, y los flujos de esa clave que llegan entonces no generan otra alerta. Esos flujos se escriben en `alerts.flows.jsonl` con el campo `alert_id` de la alerta en enfriamiento. Así, un ataque largo queda entero bajo una sola alerta: el backend une los flujos de `flow_ids` y los que traen `alert_id`. Un flujo marcado que no entra en ninguna alerta (por debajo del umbral de agregación) no lleva `alert_id`.
- `alert_id` y `flow_id` son obligatorios en v1. Los ficheros de sesiones de la Fase 1, que no los tienen, no se ingieren.

#### `traffic.flows.jsonl` (campos mínimos)

`flow_id`, `first_ts`, `last_ts`, `src_ip`, `src_port`, `src_mac`, `dst_ip`, `dst_port`, `dst_mac`, `protocol`, `ip_version`, `src2dst_bytes`, `dst2src_bytes`, `src2dst_packets`, `dst2src_packets`, `in_scope` (el resultado de `in_scope`, para que el backend pueda excluir multicast y broadcast) y `expiration` (si el flujo terminó por inactividad, por el corte de 120 s o por fin de captura).

- **Orientación:** cliente → servidor con la misma regla de `orient_endpoints` que las alertas. Si se intercambian los extremos, también se intercambian MACs, bytes y paquetes, para que `src2dst` siga significando "del cliente al servidor".
- **Flujos largos:** nfstream corta un flujo largo cada 120 s y emite cada trozo como un flujo aparte. Cada trozo es una línea con sus propios bytes, así que sumar las líneas da el total correcto sin contar dos veces.
- **Las MACs** solo identifican dispositivos de la LAN. Para una IP externa, la MAC que se ve es la del propio PC (el router).
- **Sin *features***, para no inflar el fichero y para que el modelo y el contrato sigan separados.

#### `dns.jsonl`

`ts`, `client_ip`, `qname`, `qtype`, `answers` (lista de IPs o nombres; vacía si no hubo respuesta), `cached` (si `dnsmasq` respondió de su caché). Sale del registro de `dnsmasq` (`log-queries`). El colector junta en una sola línea la consulta y sus respuestas.

#### `leases.jsonl`

`ts`, `event` (`alta`, `renovacion` o `baja`), `mac`, `ip`, `hostname` (puede faltar) y `expires`. Sale de comparar periódicamente `dnsmasq.leases` con la lectura anterior. Al arrancar, el colector emite un `alta` por cada concesión vigente, para que el backend pueda reconstruir el estado leyendo solo este fichero.

### Cambios en la detección (lo que se implementa en esta fase)

1. **`nids.live --out-dir DIR`** escribe los ficheros del contrato. `traffic.flows.jsonl` recibe cada fila que sale de nfstream, antes del filtro de alcance y de la clasificación, con su `flow_id`. La escritura no puede frenar la captura: si falla o no da abasto, se cuenta y se avisa igual que los descartes de la cola.
2. **`flow_id`, `alert_id`, `flow_ids`** y el `alert_id` de los flujos en enfriamiento, en los ficheros que ya existen.
3. **`nids.collect`, un comando nuevo** (`sudo .venv/bin/python -m nids.collect --out-dir data/live`). Sigue el registro de `dnsmasq` y compara `dnsmasq.leases` periódicamente. Escribe `dns.jsonl` y `leases.jsonl`. Es independiente de `nids.live`: uno puede funcionar sin el otro.
4. **`net-up.sh` activa el registro DNS** (`log-queries` y `log-facility=/run/nids/dnsmasq.log`). `net-down.sh` borra también `dnsmasq.log` antes del `rmdir` de `/run/nids`. Se prueba con `--dry-run` y con los tests de `test_net_scripts.py`. Lo ejecuta el usuario.
5. **`net-up.sh` redirige el DNS** (decisión del usuario). Una cadena `prerouting` de tipo `nat`, dentro de la tabla `inet nids`, hace DNAT a `192.168.50.1:53` de toda consulta UDP o TCP al puerto 53 que entre por `br-nids` con destino distinto de `192.168.50.1`. Así los dispositivos con un DNS fijo (por ejemplo `8.8.8.8`) también pasan por `dnsmasq` y aparecen en `dns.jsonl`. El dispositivo sigue viendo la respuesta como si viniera del servidor que eligió. El DNS cifrado (DoT en el puerto 853, DoH sobre HTTPS) no se redirige y no aparece. Las guías lo dicen. La regla vive solo en `inet nids`, así que `net-down.sh` la quita al borrar la tabla, como el resto. Se prueba con `--dry-run` y con los tests de los scripts de red.
6. **JSON Schema en `contract/v1/`**, uno por fichero, con un ejemplo válido de cada uno. Tests de Python que validan contra el esquema lo que escriben `nids.live`, `nids.collect` y `nids.fakedata`.
7. **El runbook** explica cómo arrancar `nids.collect` junto a `nids.live` y avisa de que el registro DNS guarda la navegación de quien se conecte a la red del laboratorio. El runbook, el README y la guía del dataset dejan de decir que el ajuste fino va en la Fase 2: pasa a una fase posterior.
8. **`.gitignore`:** se añaden `data/live/` y `data/sample/`, y una excepción para que `contract/v1/examples/*.jsonl` sí se versione (hoy `alerts*.jsonl` lo ignoraría).

Lo que **no** cambia: `nids.features`, `nids.config` (timeouts y columnas), `in_scope`, el modelo y la agregación de alertas, salvo el `alert_id` y los `flow_ids`.

### Datos de prueba (`nids.fakedata`)

- Comando: `uv run python -m nids.fakedata --out data/sample --days 7 --seed 1`. Genera todos los ficheros del contrato, con el esquema verificado. Con la misma semilla, el resultado es idéntico.
- Modo en directo: `--live` escribe las líneas poco a poco, con la hora actual, para probar la ingesta continua y las alertas en tiempo real sin laboratorio.
- **Contenido inventado:**
  - Entre 6 y 8 dispositivos ficticios con fabricantes y hostnames creíbles: móviles (uno con MAC aleatoria, es decir, sin fabricante), portátil, tele, cámara y consola.
  - Ritmo diario con picos de tarde, valles de noche y algún pico puntual, como una descarga grande.
  - Destinos externos y dominios de servicios conocidos, con IPs de documentación o de rangos públicos plausibles. Ninguno sale del tráfico del usuario.
  - Ataques de todas las clases (`PortScan`, `DoS`, `DDoS`, `FuerzaBruta`) desde un atacante de la LAN, con sus flujos en `alerts.flows.jsonl`.
  - Unas pocas alertas creíbles como falsa alarma, para probar el marcado.
- **Calibración:** para que lo inventado se parezca a lo real, se mira en local cómo son `movil.pcap` y `lab-ataques.pcap`: proporción de TCP, UDP y DNS, tamaños y duraciones típicas, flujos por minuto y forma de las alertas reales. Al repositorio solo pasan parámetros generales (por ejemplo "unos 40 flujos por minuto por móvil"), nunca IPs, MACs, dominios ni horas reales.
- En el repositorio se versiona el generador y una muestra pequeña en `contract/v1/examples/`. Los días completos se generan en cada PC.

### Espacio de trabajo del equipo

Estructura del repositorio (monorepo, es decir, un solo repositorio con todo):

```
src/nids/           detección (usuario)
contract/v1/        JSON Schema + ejemplos (frontera detección ↔ backend)
backend/            Rust (compañero de backend)
frontend/           Angular (compañero de frontend)
docker-compose.yml  PostgreSQL para desarrollo
.env.example        variables de entorno de ejemplo (sin secretos reales)
docs/fase2/         guías: backend, frontend, git, contrato
```

- `backend/` y `frontend/` se entregan con un README que enlaza su guía y los comandos exactos para crear el proyecto. El esqueleto lo crea cada compañero, con las versiones de herramientas que instale.
- **PostgreSQL con Docker Compose:** una versión fija (PostgreSQL 17), el puerto publicado solo en `127.0.0.1` y un volumen con nombre. Las credenciales van en `.env`, que está en `.gitignore`. `.env.example` lleva valores de desarrollo.
- **Guía de git** (`docs/fase2/guia-git.md`), para gente con poca experiencia y con los comandos exactos:
  - `main` siempre funciona. Nadie trabaja directamente en ella.
  - Una rama corta por tarea: `feat/backend-ingesta-alertas`, `feat/frontend-pagina-alertas`, `fix/...`. Mismos prefijos de commit que el proyecto (`feat:`, `fix:`, `chore:`, `docs:`).
  - Pull Request en GitHub para unir a `main`, revisado por otro compañero.
  - Cambios en `contract/` que revisan detección y backend. Cambios en la API que revisan backend y frontend.
  - Cómo actualizar la rama con `main`, resolver un conflicto y no subir secretos ni datos.
  - Pasos para el usuario: añadir colaboradores y proteger `main` (Pull Request obligatorio y al menos una aprobación).

### Backend (lo que su guía debe pedir)

Pila propuesta. La pila es decisión del equipo; las piezas concretas son una propuesta y el compañero puede cambiarlas:

- **Axum** como framework web y **Tokio** para la concurrencia.
- **SQLx** con PostgreSQL y migraciones versionadas en `backend/migrations/`.
- **utoipa** para generar la especificación OpenAPI y servir la documentación de la API en `/api/docs`. Es la que usa el frontend.
- **argon2** para la contraseña y **jsonschema** para validar en los tests los ficheros de `contract/v1/`.

**Qué tiene que leer del proyecto:** el README, `docs/fase2/contrato.md`, `contract/v1/`, el apartado de alertas del runbook (qué es una alerta por flujo y una agregada, qué es atacante y objetivo, el retraso del *idle timeout*) y este documento. No necesita leer el código del modelo.

**Servicios:**

1. **Ingesta.** Una tarea por fichero del contrato. Lee las líneas nuevas cada segundo y las inserta en PostgreSQL de forma idempotente: leer dos veces la misma línea no duplica nada. Para eso usa los ids (`alert_id`, `flow_id`) y, donde no los hay, la posición guardada en una tabla de progreso por fichero. Detecta ficheros sustituidos o truncados. Una línea que no cumple el esquema se registra y se salta, sin parar la ingesta. Las líneas de `alerts.flows.jsonl` cuyo flujo aún no ha llegado en `traffic.flows.jsonl` no pueden fallar por eso.
2. **Enriquecimiento.**
   - País y ASN de cada IP externa, con una base en formato `.mmdb`: DB-IP Lite, gratuita y sin cuenta, o MaxMind GeoLite2.
   - Fabricante a partir del OUI de la MAC, con la lista pública del IEEE o el fichero `manuf` de Wireshark.
   - Las rutas a esos ficheros van en variables de entorno. Si faltan, el panel muestra "desconocido" y todo lo demás funciona.
   - Una MAC con el bit de "administrada localmente" activo se muestra como aleatoria, sin fabricante.
3. **Resúmenes.** Una tarea periódica que agrega por minuto y por hora, desde `traffic.flows.jsonl`, el tráfico total y el tráfico por host, por conversación y por destino externo. Los bytes de un flujo se reparten de forma proporcional entre los minutos que van de `first_ts` a `last_ts`. Para el total y el gráfico se excluyen los flujos con `in_scope = false` (multicast y broadcast). Así las consultas de 7 y 30 días son rápidas.
4. **Retención.** Una tarea diaria que borra lo que haya superado su plazo (ver "Retención").
5. **Tiempo real.** Un canal *Server-Sent Events* que avisa al navegador de alertas nuevas y de cambios de estado.
6. **Autenticación.** Una sola cuenta. La contraseña se guarda con argon2 y la cuenta se crea con un comando del backend (por ejemplo `nids-backend create-user`), nunca con credenciales escritas en el código. La sesión va en una cookie `HttpOnly` y `SameSite=Strict`. Todas las rutas salvo login y health exigen sesión.

**Entidades (tablas):**

| Entidad | Contenido | Origen |
|---|---|---|
| `alert` | `alert_id`, clase, rol, IP, objetivo, flujos, confianza, primer y último flujo, puertos, pares. Más `status` (`nueva`, `revisada`, `falsa_alarma`), sin modificar los datos del modelo. | `alerts.jsonl` |
| `alert_event` | Historial de una alerta: cambio de estado o nota, con texto, usuario y hora. Nunca se borra ni se edita. | Panel |
| `flow_alert` | Flujo marcado: `flow_id`, `alert_id` (si entró en una agregada), clase, confianza y extremos. | `alerts.flows.jsonl` |
| `traffic_flow` | Flujos de `traffic.flows.jsonl`. | `traffic.flows.jsonl` |
| `dns_query` | Consultas DNS. | `dns.jsonl` |
| `device` | Un dispositivo por MAC: IP actual, hostname, fabricante, primera y última vez visto, bytes totales. | `leases.jsonl` + `traffic_flow` |
| `ip_info` | Caché de país y ASN por IP externa. | Enriquecimiento |
| resúmenes | Tablas por minuto y por hora (tráfico total, por host, por conversación, por destino). | Tarea de resúmenes |
| `app_user`, `session` | La cuenta y sus sesiones. | Autenticación |
| `ingest_offset` | Hasta dónde se ha leído cada fichero. | Ingesta |

**Endpoints** (prefijo `/api/v1`, JSON). Todos los listados aceptan `from` y `to` (ISO 8601) y paginan con `page` y `page_size`.

| Método y ruta | Qué devuelve o hace |
|---|---|
| `POST /auth/login`, `POST /auth/logout`, `GET /auth/me` | Sesión de la única cuenta. |
| `GET /health` | Estado del backend, de la base de datos y de la ingesta: último dato leído de cada fichero. Sirve para que el panel avise si el detector lleva rato sin escribir. |
| `GET /overview` | Tarjetas del Resumen: alertas nuevas, ataques en el rango, tráfico total y dispositivos activos. |
| `GET /alerts` | Lista filtrable por `status`, `label`, `ip`, `from` y `to`. |
| `GET /alerts/{id}` | Detalle de una alerta. |
| `GET /alerts/{id}/flows` | Sus flujos, paginados. |
| `GET /alerts/{id}/events` | Su historial. |
| `PATCH /alerts/{id}` | Cambia `status`, con `note` opcional. Crea un `alert_event`. |
| `POST /alerts/{id}/notes` | Añade una nota sin cambiar el estado. |
| `GET /alerts/export` | Alertas revisadas y falsas alarmas del rango, con sus flujos, en JSONL. Sirve como etiquetas para el futuro ajuste fino: los flujos no llevan *features*, que se recalculan desde la grabación de la sesión. |
| `GET /stream` | SSE: eventos `alert.created` y `alert.updated`. |
| `GET /traffic/series` | Serie de bytes y paquetes de subida y bajada, con `step` = `minute` u `hour`, y los picos marcados. |
| `GET /traffic/top-hosts` | Hosts de la LAN por bytes, con subida, bajada y total. |
| `GET /traffic/top-conversations` | Parejas origen ↔ destino por bytes, con flujos y duración. |
| `GET /destinations/countries`, `/destinations/asns`, `/destinations/domains` | Rankings de destinos externos. |
| `GET /devices` | Inventario. |
| `GET /devices/{mac}` | Detalle de un dispositivo. |
| `GET /devices/{mac}/traffic`, `/conversations`, `/domains`, `/alerts` | Lo mismo que las páginas generales, filtrado a ese dispositivo. |

**Definición de pico:** un intervalo cuyo tráfico supera la media del rango más 2 desviaciones típicas. La guía lo fija así para que backend y frontend lo calculen igual. El cálculo lo hace el backend y el frontend solo lo dibuja.

**Configuración** (variables de entorno): `DATABASE_URL`, `NIDS_DATA_DIR`, `NIDS_BIND` (por defecto `127.0.0.1:8080`), `NIDS_GEOIP_COUNTRY`, `NIDS_GEOIP_ASN`, `NIDS_OUI_FILE` y `NIDS_LAN_SUBNET` (por defecto `192.168.50.0/24`, para separar los hosts internos de los destinos externos).

**Tests mínimos:** ingesta de los ejemplos de `contract/v1/examples/` (incluida la idempotencia y un fichero truncado), cambio de estado con historial, autenticación obligatoria y cálculo de picos.

### Frontend (lo que su guía debe pedir)

Pila propuesta: Angular reciente con componentes *standalone* y enrutado, `HttpClient` con un *interceptor* para la sesión y los errores 401, y `EventSource` para el canal SSE. Para las gráficas, **ECharts con ngx-echarts**, que maneja bien series temporales largas, zoom y mapas de países. Los tipos de TypeScript se generan desde el OpenAPI del backend (por ejemplo con `openapi-typescript`), para que un campo cambiado en la API falle al compilar. En desarrollo, el proxy de Angular manda `/api` al backend, así que la cookie funciona sin configurar CORS.

**Qué tiene que leer del proyecto:** el README, este documento (apartados "Frontend" y "Backend → Endpoints"), el apartado de alertas del runbook (para entender clase, atacante, objetivo, confianza y por qué una alerta llega con unos 15 a 30 s de retraso) y `/api/docs` cuando el backend esté en marcha.

**Mientras no haya backend:** puede trabajar con respuestas de ejemplo que sigan el OpenAPI o con un *mock*, hasta que existan los primeros endpoints.

**Elementos comunes:** barra de navegación (Resumen, Alertas, Tráfico, Destinos externos, Dispositivos), contador de alertas nuevas siempre visible y actualizado por SSE, selector de rango (1 h, 24 h, 7 días, 30 días; por defecto 24 h) que se conserva al cambiar de página, y botón de salir. Un aviso visible si `/health` indica que no llegan datos.

**Páginas** (estructura aprobada por el usuario sobre un boceto):

| Página | Contenido | Endpoints |
|---|---|---|
| 0. Inicio de sesión | Usuario y contraseña. | `/auth/*` |
| 1. Resumen | Tarjetas (alertas nuevas, ataques en el rango, tráfico total, dispositivos activos), gráfico de tráfico con picos marcados y alertas como puntos, lista de las últimas alertas en directo y top 5 de hosts. | `/overview`, `/traffic/series`, `/alerts`, `/stream`, `/traffic/top-hosts` |
| 2. Alertas | Lista con filtros (estado, clase, IP, fechas) y columnas hora, clase, atacante → objetivo, puertos, flujos, confianza y estado. Detalle con los datos del modelo en solo lectura, botones "Marcar revisada" y "Falsa alarma", nota opcional, historial y tabla de flujos. Botón "Exportar". | `/alerts*`, `/stream` |
| 3. Tráfico | Gráfico grande de bytes y paquetes, subida y bajada, con los picos y su hora. Top de hosts y top de conversaciones. | `/traffic/*` |
| 4. Destinos externos | Top de países (barras o mapa), de ASN y de dominios (consultas y nº de dispositivos). | `/destinations/*` |
| 5. Dispositivos | Inventario (IP, MAC, fabricante, hostname, última vez visto, volumen). Detalle con su gráfico de tráfico, conversaciones, dominios y alertas en las que aparece. | `/devices*` |

Al explicar una alerta, el panel usa los términos del runbook: atacante (el cliente, con el puerto efímero) y objetivo.

### Retención

| Dato | Plazo |
|---|---|
| Alertas, historial de alertas, flujos de alertas | Siempre |
| Inventario de dispositivos | Siempre |
| `traffic_flow`, `dns_query` | 7 días |
| Resúmenes por minuto | 30 días |
| Resúmenes por hora | 1 año |

El rango de 30 días del panel usa resúmenes por hora, el de 7 días resúmenes por minuto, y los rangos de 1 h y 24 h pueden usar los datos completos.

### Seguridad y privacidad

- El backend escucha solo en `127.0.0.1` por defecto y PostgreSQL solo en `127.0.0.1`.
- Ningún secreto en el repositorio: `.env` está ignorado y `.env.example` solo lleva valores de desarrollo.
- `.gitignore` incluye `data/live/` y `data/sample/`. Un test comprueba que `contract/v1/examples/` no contiene IPs de la subred real con MACs reales ni dominios fuera de una lista de ejemplo.
- El registro DNS y `traffic.flows.jsonl` guardan la actividad de quien se conecte a la red del laboratorio. El runbook pide avisar a esas personas.
- El backend solo lee el directorio de datos. Nunca escribe en él ni ejecuta nada del detector.

## Criterios de éxito

- En una copia limpia del repositorio, sin laboratorio, `docker compose up -d` y `uv run python -m nids.fakedata --out data/sample --days 7` producen datos válidos contra `contract/v1/`.
- `uv run pytest` pasa, incluidos los tests de contrato de `nids.live`, `nids.collect` y `nids.fakedata`.
- `nids.live` sobre `lab-ataques.pcap` produce las mismas alertas agregadas que antes (misma clase, atacante y objetivo) y además `traffic.flows.jsonl`. Cada `flow_ids` de una alerta apunta a flujos presentes en `alerts.flows.jsonl`.
- `nids.live` sobre `movil.pcap` sigue dando 0 alertas agregadas.
- `net-up.sh --dry-run` muestra la configuración de `dnsmasq` con el registro DNS y la regla de redirección en `inet nids`. `net-down.sh --dry-run` retira las dos cosas.
- El usuario, con el laboratorio en marcha, obtiene los seis ficheros en `data/live/` y todos validan contra el esquema. Este paso lo ejecuta el usuario.
- Las guías de backend, frontend y git permiten a un compañero que no ha visto el proyecto saber qué leer, qué construir primero y cómo entregar su primer Pull Request.

## Lo que queda para quien implemente

- Nombres exactos de módulos y funciones de Python, y cómo `nids.collect` sigue el registro de `dnsmasq` (formato de sus líneas y rotación).
- Cómo se da permiso de lectura a los ficheros creados con `sudo` (propietario o permisos al crearlos).
- Parámetros concretos del generador (número de dispositivos, horarios, dominios de ejemplo), dentro de lo descrito.
- Redacción de las guías y orden recomendado de las primeras tareas de cada compañero.
