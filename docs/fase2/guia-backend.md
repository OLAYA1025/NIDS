# Guía del backend del panel

Esta guía es para el compañero que construye el backend y no ha visto el proyecto. El proyecto es un NIDS (*Network Intrusion Detection System*, detector de intrusiones en red): el PC del usuario hace de router Wi-Fi para una pequeña red de laboratorio, un programa en Python (`nids.live`) mira el tráfico, un modelo de deep learning lo clasifica y, cuando ve un ataque, escribe una alerta. Otro programa (`nids.collect`) apunta las consultas DNS y los dispositivos conectados. Todo eso queda en ficheros de texto. Tu parte es el **backend**: un servicio en Rust que lee esos ficheros, los guarda en PostgreSQL y ofrece una API HTTP para el panel web que hace el compañero de frontend. No necesitas el laboratorio: hay un generador de datos inventados con el mismo formato.

El backend no implementa nada del modelo. No necesitas saber deep learning.

## Qué leer antes de empezar

1. [README.md](../../README.md): qué es el proyecto y el mapa del repositorio.
2. [contrato.md](contrato.md): los ficheros que vas a leer, sus campos y las reglas de lectura. Es lo más importante.
3. [contract/v1/](../../contract/v1/): los JSON Schema (descripción formal de cada línea) y los ejemplos.
4. El apartado "Términos que vas a leer" y el paso 8 ("Leer las alertas") de [docs/runbook-live-validation.md](../runbook-live-validation.md): qué es una alerta por flujo y una agregada, qué son atacante y objetivo, y por qué las alertas llegan con 15 a 30 s de retraso (el *idle timeout*: un flujo se evalúa cuando lleva 15 s sin paquetes).
5. El diseño de esta fase, [docs/superpowers/specs/2026-12-03-nids-phase2-design.md](../superpowers/specs/2026-12-03-nids-phase2-design.md), sobre todo los apartados "Backend", "Retención" y "Seguridad y privacidad". Si esta guía y el diseño chocan, gana el diseño.
6. [guia-git.md](guia-git.md): cómo trabajar con ramas y Pull Requests.

No hace falta leer el código del modelo (`src/nids/`).

## Pila propuesta

La pila (Rust y PostgreSQL) es decisión del equipo. Las librerías concretas son una propuesta; puedes cambiarlas si lo justificas:

- **Axum**: framework web (rutas, peticiones y respuestas HTTP).
- **Tokio**: el motor asíncrono de Rust, para tener varias tareas a la vez (una por fichero, la API, las tareas periódicas).
- **SQLx**: acceso a PostgreSQL con consultas comprobadas al compilar, y **migraciones** (scripts SQL numerados que crean y cambian las tablas) en `backend/migrations/`.
- **utoipa**: genera la especificación **OpenAPI** (un documento estándar que describe todos los endpoints, sus parámetros y sus respuestas) y sirve su documentación en `/api/docs`. El frontend genera sus tipos de TypeScript a partir de ella.
- **argon2**: para guardar la contraseña con un *hash* lento (una huella que no se puede invertir).
- **jsonschema**: para validar en los tests los ficheros de `contract/v1/` con los mismos esquemas que usa Python.

Para crear el esqueleto, mira [backend/README.md](../../backend/README.md).

## Servicios

### 1. Ingesta

Una tarea por fichero del contrato. Cada segundo lee las líneas nuevas y las inserta en PostgreSQL.

- **Idempotente**: leer dos veces la misma línea no duplica nada. Usa `alert_id` y `flow_id` como claves (por ejemplo, `INSERT ... ON CONFLICT DO NOTHING`). En `dns.jsonl` y `leases.jsonl`, que no tienen id, la protección es la posición guardada en la tabla `ingest_offset`.
- Guarda la posición en `ingest_offset` en la misma transacción que las filas insertadas, para que un corte no deje datos a medias.
- `alerts.lowconf.jsonl` se ignora en esta fase.
- Enlaza los flujos con su alerta por la **unión** del `flow_ids` de la alerta y los flujos que traen su `alert_id` (ver [contrato.md](contrato.md), "Cómo se enlazan alertas y flujos").

**Casos que la ingesta tiene que aguantar** (pasan de verdad):

- **Una última línea a medias.** El detector puede estar escribiéndola. Solo se procesa una línea que termina en `\n`; el resto se queda para la siguiente vuelta, sin avanzar la posición.
- **Ficheros truncados o sustituidos.** El usuario aparta los ficheros entre sesiones y el detector crea otros nuevos con el mismo nombre; `nids.fakedata` reescribe los suyos al generar otra vez. Si el fichero mide menos que la posición guardada o ha cambiado su inodo (el número que identifica el fichero en el disco), se vuelve a leer desde el principio. Gracias a la idempotencia no se duplica nada.
- **Una línea inválida** (no es JSON o no cumple el esquema): se escribe en el log del backend con el fichero y la posición, se salta y la ingesta sigue.
- **Flujos que llegan antes que su tráfico.** Una línea de `alerts.flows.jsonl` puede llegar antes que la línea del mismo `flow_id` en `traffic.flows.jsonl`, o no llegar nunca esta última si falló su escritura. No pongas una clave foránea de `flow_alert` hacia `traffic_flow`, o esas filas fallarían.
- **Ficheros que no existen.** Si `nids.collect` no está en marcha, faltan `dns.jsonl` y `leases.jsonl`. La tarea espera a que aparezcan.

### 2. Enriquecimiento

- **País y ASN** de cada IP externa. El ASN (*Autonomous System Number*) identifica la red de la empresa a la que pertenece la IP, por ejemplo Google o Cloudflare. Se lee de una base en formato `.mmdb` y se guarda en la caché `ip_info`.
- **Fabricante** a partir de la MAC. Los 3 primeros bytes de una MAC (el **OUI**) identifican al fabricante de la tarjeta de red.
- Una MAC con el bit de "administrada localmente" activo (el bit `0x02` del primer byte; en la práctica, las MACs cuyo segundo carácter es `2`, `6`, `a` o `e`, como `7a:3f:c2:...`) es **aleatoria**: los móviles modernos la inventan para no ser rastreados. Se muestra como "aleatoria", sin fabricante.
- Si falta alguna base, el panel muestra "desconocido" y todo lo demás funciona.

Las bases se descargan aparte, en cada PC, y **no se suben a git**:

| Dato | Opción | Dónde | Licencia |
|---|---|---|---|
| País y ASN | DB-IP Lite ("IP to Country Lite" e "IP to ASN Lite", formato MMDB). Gratuita y sin cuenta. Recomendada. | <https://db-ip.com/db/lite.php> | Creative Commons Attribution 4.0. Obliga a citar a DB-IP con un enlace a <https://db-ip.com> en las páginas que muestran sus datos (lo pone el frontend). |
| País y ASN | MaxMind GeoLite2 (Country y ASN). Necesita una cuenta gratuita y una clave de licencia. | <https://dev.maxmind.com/geoip/geolite2-free-geolocation-data> | GeoLite End User License Agreement: pide atribución y borrar las bases antiguas a los 30 días de cada versión nueva. |
| Fabricantes | Lista pública del IEEE (el organismo que reparte los OUI). | <https://standards-oui.ieee.org/oui/oui.csv> | Pública; revisa las condiciones de uso en la web del IEEE. |
| Fabricantes | Fichero `manuf` de Wireshark (los mismos datos en un formato más fácil). | <https://www.wireshark.org/download/automated/data/manuf> | Se distribuye con Wireshark (GPL v2); los datos vienen del IEEE. |

Guarda los ficheros fuera del repositorio (por ejemplo en `~/nids-bases/`) y pon sus rutas completas en `.env`. Si los dejas dentro, usa una carpeta ignorada por git como `data/raw/`; una carpeta nueva bajo `data/` no está ignorada.

### 3. Resúmenes

Una tarea periódica que agrega, desde `traffic_flow`, el tráfico total y el tráfico por host, por conversación (pareja origen ↔ destino) y por destino externo, por minuto y por hora. Así las consultas de 7 y 30 días son rápidas.

- **Reparto proporcional**: un flujo va de `first_ts` a `last_ts` y puede abarcar varios minutos. Sus bytes y paquetes se reparten entre esos minutos según el tiempo que pasa en cada uno. Ejemplo: un flujo de 12:00:30 a 12:02:00 con 900 bytes dura 90 s; 30 s caen en el minuto 12:00 (300 bytes) y 60 s en el 12:01 (600 bytes). Si `first_ts` = `last_ts`, todo va a ese minuto. Como nfstream corta los flujos largos cada 120 s, el error del reparto queda acotado.
- Para el total y el gráfico se excluyen los flujos con `in_scope = false` (multicast y broadcast).
- Subida y bajada: si el cliente (`src`) es de la LAN, `src2dst` es subida y `dst2src` bajada.
- Un host de la LAN es una IP dentro de `NIDS_LAN_SUBNET`; cualquier otra IP es un destino externo.
- Los resúmenes por hora se pueden calcular a partir de los de minuto.

### 4. Retención

Una tarea diaria borra lo que haya superado su plazo:

| Dato | Plazo |
|---|---|
| Alertas, historial de alertas, flujos de alertas | Siempre |
| Inventario de dispositivos | Siempre |
| `traffic_flow`, `dns_query` | 7 días |
| Resúmenes por minuto | 30 días |
| Resúmenes por hora | 1 año |

Por eso el rango de 30 días del panel usa resúmenes por hora, el de 7 días resúmenes por minuto, y los de 1 h y 24 h pueden usar los datos completos.

### 5. Tiempo real (SSE)

Un canal *Server-Sent Events* en `GET /api/v1/stream`. SSE es una conexión HTTP que el servidor mantiene abierta para enviar avisos al navegador, en un solo sentido. Eventos:

- `alert.created`: la ingesta ha guardado una alerta nueva.
- `alert.updated`: alguien ha cambiado el estado de una alerta o ha añadido una nota.

### 6. Autenticación

- Una sola cuenta. La contraseña se guarda con argon2.
- La cuenta se crea con un comando del backend (por ejemplo `nids-backend create-user`), **nunca** con credenciales escritas en el código o en el repositorio.
- La sesión va en una cookie `HttpOnly` (el JavaScript de la página no puede leerla) y `SameSite=Strict` (el navegador no la envía desde otras webs).
- Todas las rutas salvo `POST /auth/login` y `GET /health` exigen sesión y devuelven 401 sin ella.

## Entidades (tablas)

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

## Endpoints

Prefijo `/api/v1`, respuestas en JSON. Todos los listados aceptan `from` y `to` (horas ISO 8601) y paginan con `page` y `page_size`.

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
| `GET /alerts/export` | Alertas revisadas y falsas alarmas del rango, con sus flujos, en JSONL. Servirán como etiquetas para un futuro ajuste fino del modelo: los flujos no llevan *features*, que se recalculan desde la grabación de la sesión. |
| `GET /stream` | SSE: eventos `alert.created` y `alert.updated`. |
| `GET /traffic/series` | Serie de bytes y paquetes de subida y bajada, con `step` = `minute` u `hour`, y los picos marcados. |
| `GET /traffic/top-hosts` | Hosts de la LAN por bytes, con subida, bajada y total. |
| `GET /traffic/top-conversations` | Parejas origen ↔ destino por bytes, con flujos y duración. |
| `GET /destinations/countries`, `/destinations/asns`, `/destinations/domains` | Rankings de destinos externos. |
| `GET /devices` | Inventario. |
| `GET /devices/{mac}` | Detalle de un dispositivo. |
| `GET /devices/{mac}/traffic`, `/conversations`, `/domains`, `/alerts` | Lo mismo que las páginas generales, filtrado a ese dispositivo. |

Ojo con el orden de las rutas: `GET /alerts/export` no debe confundirse con `GET /alerts/{id}`.

## Definición de pico

Un **pico** es un intervalo (un minuto o una hora, según `step`) cuyo tráfico supera la **media del rango más 2 desviaciones típicas**. La desviación típica mide cuánto se separan los valores de su media. Se calcula sobre los intervalos del rango pedido (`from` a `to`). El cálculo lo hace el backend; el frontend solo dibuja lo que recibe, así los dos lo ven igual.

## Variables de entorno

Están en [.env.example](../../.env.example). Cópialo a `.env` (que no se sube a git) y ajústalo.

| Variable | Valor por defecto o de ejemplo | Para qué |
|---|---|---|
| `DATABASE_URL` | `postgres://nids:solo_desarrollo@127.0.0.1:5432/nids` | Conexión a PostgreSQL. |
| `NIDS_DATA_DIR` | `data/sample` | Directorio de datos que lee la ingesta. En el PC del usuario, `data/live`. `data/sample` es relativa a la raíz del repositorio: arranca el backend desde la raíz o pon una ruta absoluta. Desde `backend/` apuntaría a una carpeta que no existe y el panel quedaría vacío sin dar error. |
| `NIDS_BIND` | `127.0.0.1:8080` | Dirección y puerto donde escucha la API. Solo en local. |
| `NIDS_LAN_SUBNET` | `192.168.50.0/24` | Subred del laboratorio, para separar hosts internos de destinos externos. |
| `NIDS_GEOIP_COUNTRY` | vacío | Ruta a la base `.mmdb` de países. |
| `NIDS_GEOIP_ASN` | vacío | Ruta a la base `.mmdb` de ASN. |
| `NIDS_OUI_FILE` | vacío | Ruta a la lista de fabricantes. |
| `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB` | `nids`, `solo_desarrollo`, `nids` | Los usa `docker-compose.yml` para crear la base de datos. |

## Tests mínimos

- Ingesta de los ejemplos de `contract/v1/examples/`, incluidos:
  - idempotencia (ingerir dos veces da las mismas filas),
  - un fichero truncado o sustituido (no se pierde ni se duplica nada),
  - una última línea a medias (no se procesa hasta que se completa),
  - una línea inválida (se salta y la ingesta sigue).
- Cambio de estado de una alerta con su entrada en el historial.
- Autenticación obligatoria: una ruta protegida sin sesión devuelve 401.
- Cálculo de picos con una serie conocida.

## Orden sugerido de las primeras tareas

Cada una es una rama y un Pull Request (ver [guia-git.md](guia-git.md)):

1. Esqueleto (`cargo new`), conexión a PostgreSQL, primera migración y `GET /health`.
2. Ingesta de `alerts.jsonl` y `alerts.flows.jsonl`, con sus tests.
3. `GET /alerts`, `GET /alerts/{id}` y `GET /alerts/{id}/flows`, con OpenAPI en `/api/docs`. Con esto el frontend ya puede trabajar con datos reales del backend.
4. Autenticación (`create-user`, login, cookie, 401).
5. SSE (`/stream`) y `PATCH /alerts/{id}` con historial.
6. Ingesta de `traffic.flows.jsonl`, resúmenes y `/traffic/*`.
7. El resto: DNS, dispositivos, enriquecimiento, destinos, retención y exportación.

## Cómo arrancar con datos de prueba

Necesitas Docker (con Docker Compose), [uv](https://docs.astral.sh/uv/) y Rust. Desde la raíz del repositorio:

```bash
cp .env.example .env
docker compose up -d
uv sync
uv run python -m nids.fakedata --out-dir data/sample
uv run python -m nids.contract check data/sample
```

- `docker compose up -d` arranca PostgreSQL 17 en segundo plano, escuchando solo en `127.0.0.1:5432`. Los datos quedan en un volumen de Docker que aparece como `nids_nids-pg` (`docker volume ls`). `docker compose down` lo para sin borrar los datos.
- `uv sync` instala las dependencias de Python del proyecto (las necesitas solo para el generador y el validador).
- `nids.fakedata` genera 7 días de datos inventados (unos 125 MB y unos segundos) en `data/sample/`: 8 dispositivos ficticios, un ritmo diario creíble y ataques de todas las clases, incluidas unas pocas alertas que parecen falsas alarmas. Opciones: `--days N`, `--seed N` (misma semilla, mismos datos) y `--scale X` (multiplica el tráfico de fondo). Al generar otra vez **sustituye** los ficheros, lo que sirve para probar que la ingesta detecta ficheros sustituidos.
- `nids.contract check` comprueba que los seis ficheros cumplen el contrato. Resultado esperado: seis líneas `... líneas OK`.

**Datos en directo**, para probar la ingesta continua y el SSE sin laboratorio:

```bash
uv run python -m nids.fakedata --out-dir data/sample/directo --live --speed 10
```

Añade líneas con la hora actual hasta que lo pares con `Ctrl+C`. `--speed 10` va diez veces más rápido que el tiempo real. Usa una carpeta aparte (`data/sample/directo`, también ignorada por git) y apunta `NIDS_DATA_DIR` a ella. El generador se niega a escribir en `data/live/`, para no mezclar datos inventados con reales. A `--speed` alto, cada DDoS da primero una alerta con `role: "destino"` y después una alerta con `role: "origen"` por cada atacante; con `--speed 1` (y en los datos por lotes) solo sale la de `destino`.

Cuando el panel esté hecho, en el PC del usuario basta con cambiar `NIDS_DATA_DIR` a `data/live`.

## Seguridad y privacidad

- El backend escucha solo en `127.0.0.1` por defecto, y PostgreSQL también. Nada se abre a la red.
- Ningún secreto en el repositorio: `.env` está en `.gitignore` y `.env.example` solo lleva valores de desarrollo.
- `data/live/` (datos reales) y `data/sample/` (datos de prueba) no se suben nunca. Los datos reales guardan la navegación de quien se conecte a la red del laboratorio.
- El backend solo **lee** el directorio de datos. Nunca escribe en él ni ejecuta nada del detector.
