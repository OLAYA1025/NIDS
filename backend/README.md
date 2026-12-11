# Backend del panel

Backend en Rust (Axum y SQLx): lee los ficheros JSONL del detector y del colector, los guarda en PostgreSQL y ofrece la API del panel.

Guía para empezar: [docs/fase2/guia-backend.md](../docs/fase2/guia-backend.md).

## Estado

| Tarea de la guía | Estado |
|---|---|
| 1. Esqueleto, PostgreSQL, primera migración y `GET /health` | Hecha |
| 2. Ingesta de `alerts.jsonl` y `alerts.flows.jsonl` | Hecha |
| 3. `GET /alerts*` y OpenAPI en `/api/docs` | Hecha |
| 4. Autenticación (`create-user`, login, cookie, 401) | Hecha |
| 5. Tiempo real (`/stream`), cambio de estado, notas e historial | Hecha |
| 6. Tráfico: ingesta de `traffic.flows.jsonl`, resúmenes por minuto y hora, `/traffic/*` con picos | Hecha |
| 7. DNS, dispositivos, destinos, `/overview`, exportación y retención | Hecha |

## Arquitectura hexagonal

La idea: el núcleo (reglas del negocio y casos de uso) no sabe nada de PostgreSQL ni de HTTP. Se comunica con el exterior a través de **puertos** (*traits* de Rust, es decir, interfaces), y los **adaptadores** implementan esos puertos con una tecnología concreta. Así el núcleo se prueba sin base de datos y una tecnología se puede cambiar sin tocarlo.

Cada capa es un *crate* (una librería) del *workspace* de Cargo. Un crate solo puede usar los crates que declara en su `Cargo.toml`, así que es el compilador el que impide que, por ejemplo, el dominio use SQLx.

```
                       ┌─► adapter-http ─────┐
                       ├─► adapter-postgres ─┤
nids-backend (binario) ├─► adapter-files ────┼──► application ──► domain
                       ├─► adapter-security ─┤
                       └─► adapter-enrich ───┘
```

| Crate | Qué contiene |
|---|---|
| `crates/domain` | Tipos y reglas puras, sin E/S: alertas y su revisión, tráfico (subida/bajada según quién está en la LAN, resúmenes, picos), DNS, concesiones, dispositivos (MAC aleatoria, OUI), retención. |
| `crates/application` | Puertos (*traits*) y casos de uso: `IngestFile`, `AlertService`, `AuthService`, `TrafficService`, `NetworkService`, `EnrichIps`, `Retention`, `CheckHealth`. Se prueban con adaptadores falsos. |
| `crates/adapter-files` | Lee los JSONL del contrato por trozos, recordando la posición, y valida cada línea con los esquemas de `contract/v1/`. |
| `crates/adapter-postgres` | Implementa los puertos con SQLx. Incluye las migraciones de `migrations/`. |
| `crates/adapter-http` | Rutas de Axum bajo `/api/v1`, los tipos JSON (`*Dto`), la cookie de sesión y el canal en tiempo real. |
| `crates/adapter-security` | Contraseñas con argon2 y tokens de sesión aleatorios (se guarda solo su SHA-256). |
| `crates/adapter-enrich` | País y ASN con bases `.mmdb` (DB-IP Lite o MaxMind GeoLite2) y fabricantes por OUI. Opcional. |
| `nids-backend` | Binario: lee la configuración, crea los adaptadores (`src/lib.rs`, raíz de composición), lanza las tareas de fondo (`src/workers.rs`) y arranca el servidor. |

Para añadir una funcionalidad, el orden suele ser: regla en `domain` (con tests), puerto y caso de uso en `application` (con tests con adaptadores falsos), implementación en el adaptador, ruta en `adapter-http` y conexión en `nids-backend/src/lib.rs`.

La guía proponía crear un solo crate con `cargo new --name nids-backend .`. Se optó por el workspace de varios crates para que la arquitectura la compruebe el compilador.

### Tareas de fondo

- **Ingesta**: una por fichero del contrato (`alerts.jsonl`, `alerts.flows.jsonl`, `traffic.flows.jsonl`, `dns.jsonl`, `leases.jsonl`). Cada segundo lee las líneas nuevas de `NIDS_DATA_DIR`; reiniciar no duplica nada. El backend solo lee ese directorio.
- **Enriquecimiento**: si hay bases de país o ASN, cada 10 s busca IPs externas nuevas y guarda su país y red en la tabla `ip_info`.
- **Retención**: al arrancar y cada 24 h. Flujos de tráfico y DNS: 7 días. Resúmenes por minuto: 30 días. Por hora: 1 año. Las alertas, sus flujos, su historial y el inventario se guardan siempre. Ojo: los ficheros de `contract/v1/examples/` son del 3 de diciembre de 2026, así que su tráfico y su DNS se borran en cuanto pasan 7 días; para probar con datos actuales, `uv run python -m nids.fakedata`.

## Requisitos

- Rust estable (`rustup`, <https://rustup.rs>). En Windows, además, las herramientas de compilación de C++ de Visual Studio.
- Docker, para PostgreSQL.

## Comandos

Desde la raíz del repositorio:

```bash
cp .env.example .env          # solo la primera vez (en Windows: copy .env.example .env)
docker compose up -d          # PostgreSQL 17 en 127.0.0.1:5432
cargo run --manifest-path backend/Cargo.toml -p nids-backend -- create-user admin   # pide la contraseña dos veces
cargo run --manifest-path backend/Cargo.toml -p nids-backend                        # arranca la API
```

Si el puerto 5432 ya está ocupado (por ejemplo, por un PostgreSQL instalado en Windows), crea un `docker-compose.override.yml` (está en `.gitignore`) que publique `127.0.0.1:5433:5432` y pon el 5433 en `DATABASE_URL`.

Resultado esperado: el log dice `base de datos lista y migraciones aplicadas` y `API en http://127.0.0.1:8080/api/v1/health`. La documentación interactiva está en <http://127.0.0.1:8080/api/docs>.

Probar a mano con `curl` (la cookie se guarda en `cookies.txt`):

```bash
curl http://127.0.0.1:8080/api/v1/health
curl -c cookies.txt -H 'Content-Type: application/json' \
     -d '{"username":"admin","password":"<tu contraseña>"}' http://127.0.0.1:8080/api/v1/auth/login
curl -b cookies.txt "http://127.0.0.1:8080/api/v1/overview"
```

`create-user` también acepta `--password-stdin` (lee la contraseña de la entrada estándar, para scripts). Si la cuenta existe, cambia su contraseña y cierra sus sesiones.

Desde `backend/`:

```bash
cargo test                          # tests sin base de datos
cargo test -- --include-ignored     # también los de PostgreSQL (necesita docker compose up -d y .env)
cargo clippy --all-targets          # avisos de estilo y errores típicos
cargo fmt                           # formatea el código
```

Los tests de PostgreSQL crean una base de datos temporal por test (`#[sqlx::test]`), así que no tocan tus datos.

## API

Todo cuelga de `/api/v1`. Salvo `health`, `auth/login` y `auth/logout`, todo pide la cookie de sesión (si falta, `401`). Las listas devuelven `{items, page, page_size, total}` y aceptan `page` y `page_size` (máximo 500). Los rangos usan `from` y `to` en ISO 8601 (por defecto, las últimas 24 h). Las fechas salen en UTC con milisegundos. El detalle de cada ruta está en `/api/docs`.

| Ruta | Qué devuelve |
|---|---|
| `GET /health` | Estado de la base de datos y de cada fichero (si llegan datos). |
| `POST /auth/login`, `POST /auth/logout`, `GET /auth/me` | Sesión con cookie `HttpOnly; SameSite=Strict` de 7 días. |
| `GET /alerts` | Alertas con filtros (`label`, `status`, `ip`, `from`, `to`). |
| `GET /alerts/{id}`, `PATCH /alerts/{id}` | Detalle; cambio de estado (`nueva`, `revisada`, `falsa_alarma`) con nota opcional. |
| `GET /alerts/{id}/flows`, `POST /alerts/{id}/notes`, `GET /alerts/{id}/events` | Flujos de la alerta; añadir nota; historial (no se puede borrar). |
| `GET /alerts/export` | Alertas revisadas y falsas alarmas con flujos e historial, en JSONL, para reentrenar el modelo. |
| `GET /stream` | Server-Sent Events: `alert.created`, `alert.updated`, `resync`. |
| `GET /traffic/series` | Serie de bytes de subida y bajada (`step=minute|hour`), con picos marcados. |
| `GET /traffic/top-hosts`, `GET /traffic/top-conversations` | Los equipos de la LAN y las conversaciones con más tráfico. |
| `GET /overview` | Tarjetas del Resumen: alertas nuevas y pendientes, ataques por clase, bytes y dispositivos activos. |
| `GET /destinations/countries`, `/asns`, `/domains` | Destinos por país, por red (ASN) y dominios por consultas DNS. Sin bases, `desconocido`. |
| `GET /devices`, `GET /devices/{mac}` | Inventario: MAC, IP, nombre, fabricante (`aleatoria` si la MAC es aleatoria), primera y última vez visto, bytes. |
| `GET /devices/{mac}/traffic`, `/conversations`, `/domains`, `/alerts` | El tráfico, las conversaciones, los dominios y las alertas de ese dispositivo. |

## Variables de entorno

Las lee de `.env` (ver [.env.example](../.env.example)).

| Variable | Para qué |
|---|---|
| `DATABASE_URL` | Conexión a PostgreSQL. Obligatoria. Nunca se escribe en el log. |
| `NIDS_BIND` | Dirección de la API. Por defecto `127.0.0.1:8080`. Si no es local, el backend avisa en el log. |
| `NIDS_DATA_DIR` | Directorio con los JSONL del contrato. Por defecto `data/live`. Para probar: `contract/v1/examples` o `data/sample`. |
| `NIDS_LAN_SUBNET` | Subred del laboratorio. Por defecto `192.168.50.0/24`. Decide qué es subida y qué es bajada. |
| `NIDS_GEOIP_COUNTRY` | Opcional. Base `.mmdb` de países (DB-IP Lite *country* o GeoLite2-Country). Si se usa DB-IP Lite, el panel debe citar a DB-IP. |
| `NIDS_GEOIP_ASN` | Opcional. Base `.mmdb` de redes (DB-IP Lite *ASN* o GeoLite2-ASN). |
| `NIDS_OUI_FILE` | Opcional. Lista de fabricantes: el CSV del IEEE (`oui.csv`) o el `manuf` de Wireshark. |

Si una ruta opcional está mal, el backend lo avisa en el log y sigue sin esa información. Las bases no se versionan: van fuera de git (por ejemplo en `data/geo/`).
