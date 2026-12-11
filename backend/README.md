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
| 7. DNS, dispositivos, destinos, `/overview`, exportación y retención | Pendiente |

## Arquitectura hexagonal

La idea: el núcleo (reglas del negocio y casos de uso) no sabe nada de PostgreSQL ni de HTTP. Se comunica con el exterior a través de **puertos** (*traits* de Rust, es decir, interfaces), y los **adaptadores** implementan esos puertos con una tecnología concreta. Así el núcleo se prueba sin base de datos y una tecnología se puede cambiar sin tocarlo.

Cada capa es un *crate* (una librería) del *workspace* de Cargo. Un crate solo puede usar los crates que declara en su `Cargo.toml`, así que es el compilador el que impide que, por ejemplo, el dominio use SQLx.

```
nids-backend (binario) ──► adapter-http ──────► application ──► domain
                       └─► adapter-postgres ──┘
```

| Crate | Qué contiene | Depende de |
|---|---|---|
| `crates/domain` | Tipos y reglas puras. Hoy: la regla de salud (`HealthReport::evaluate`: ¿responde la base de datos?, ¿siguen llegando datos?). | Nada del workspace (solo `chrono`). |
| `crates/application` | Puertos (`DatabaseProbe`, `IngestProgressReader`, `Clock`) y casos de uso (`CheckHealth`). | `domain` |
| `crates/adapter-postgres` | Implementa los puertos con SQLx. Incluye las migraciones de `migrations/`. | `application`, `domain` |
| `crates/adapter-http` | Rutas de Axum bajo `/api/v1` y los tipos JSON (`*Dto`). | `application`, `domain` |
| `nids-backend` | Binario: lee la configuración, crea los adaptadores, los conecta con los casos de uso y arranca el servidor. | Todos |

Para añadir una funcionalidad, el orden suele ser: regla en `domain` (con tests), puerto y caso de uso en `application` (con tests con adaptadores falsos), implementación en `adapter-postgres`, ruta en `adapter-http` y conexión en `nids-backend/src/main.rs`.

La guía proponía crear un solo crate con `cargo new --name nids-backend .`. Se optó por el workspace de varios crates para que la arquitectura la compruebe el compilador.

## Requisitos

- Rust estable (`rustup`, <https://rustup.rs>). En Windows, además, las herramientas de compilación de C++ de Visual Studio.
- Docker, para PostgreSQL.

## Comandos

Desde la raíz del repositorio:

```bash
cp .env.example .env          # solo la primera vez (en Windows: copy .env.example .env)
docker compose up -d          # PostgreSQL 17 en 127.0.0.1:5432
cargo run --manifest-path backend/Cargo.toml -p nids-backend
```

Resultado esperado: el log dice `base de datos lista y migraciones aplicadas` y `API en http://127.0.0.1:8080/api/v1/health`. En otra terminal:

```bash
curl http://127.0.0.1:8080/api/v1/health
```

Resultado esperado mientras no haya ingesta: `{"status":"degradado","database":"ok","data_flowing":false,"files":[]}`. "Degradado" es correcto: la base de datos responde, pero todavía no llegan datos.

Desde `backend/`:

```bash
cargo test                          # tests sin base de datos
cargo test -- --include-ignored     # también los de PostgreSQL (necesita docker compose up -d y .env)
cargo clippy --all-targets          # avisos de estilo y errores típicos
cargo fmt                           # formatea el código
```

## Variables de entorno

Las lee de `.env` (ver [.env.example](../.env.example)). De momento usa:

| Variable | Para qué |
|---|---|
| `DATABASE_URL` | Conexión a PostgreSQL. Obligatoria. Nunca se escribe en el log. |
| `NIDS_BIND` | Dirección de la API. Por defecto `127.0.0.1:8080`. Si no es local, el backend avisa en el log. |
