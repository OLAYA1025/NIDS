# Decisiones del backend

Decisiones tomadas con la persona responsable del backend sobre puntos que la
documentación no fija o en los que se contradice. Si una cambia, se edita aquí
en el mismo Pull Request que cambia el código.

## Tarea 1: esqueleto (2026-12-10)

| Tema | Decisión | Motivo |
|---|---|---|
| Estado del diseño | `docs/superpowers/specs/2026-12-03-nids-phase2-design.md` se da por aprobado, aunque su cabecera diga "borrador". | `AGENTS.md` y el README ya lo tratan como aprobado. |
| PostgreSQL en desarrollo | Con Docker, usando el `docker-compose.yml` del repositorio. Lo arranca siempre la persona, nunca el asistente. | Misma versión y configuración que el resto del equipo. |
| Versión de Rust | 1.100, edición 2024, fijada en el repositorio. | Que todos compilen con la misma versión. |
| Versiones de los crates | Últimas estables: axum 0.8, sqlx 0.9, utoipa 6, entre otras. `Cargo.lock` se versiona. | Compilaciones repetibles. |
| Consultas SQL | `sqlx::query!`, que comprueba las consultas al compilar, con los ficheros `.sqlx` en git. | Detecta errores antes y permite compilar sin base de datos. |
| Crates fuera de la pila propuesta | Autorizados: `serde`, `uuid`, `chrono`, `dotenvy`, `tracing`, `clap`, `rpassword`, `ipnet`, `tower-http`, `file-id`, `maxminddb` y `csv`. Cada uno se añade cuando hace falta. | Cualquier otro se pregunta antes. |
| Crates añadidos después | `serde_json` y `tower`, solo para los tests. Además, `sqlx-cli` como herramienta de desarrollo. | Permiso general para instalar lo necesario. |
| Respuesta de `GET /health` | **Propuesta, pendiente de confirmar con frontend.** Siempre 200; el estado va en el cuerpo: `status` y `database` (`ok` o `error`) e `ingest`, con `file`, `last_data_ts` y `last_read_at` por fichero. | La documentación no fija la forma. Así el panel lee el motivo aunque falle la base. |

## Pendiente de decidir

Se pregunta al empezar cada tarea:

- **Tarea 2:** detección de ficheros sustituidos, duplicados en DNS y concesiones, validación de líneas.
- **Tareas 3 a 5:** forma de las respuestas y de los errores, rango por defecto, atacantes y objetivos, filtro por IP, sesión, `create-user`, acceso a `/api/docs`, avisos SSE de datos antiguos.
- **Tareas 6 y 7:** datos más viejos que la retención, totales por dispositivo, tráfico interno, IPv6, picos, dominios, router, historial de IPs, exportación, bases GeoIP y de fabricantes.
