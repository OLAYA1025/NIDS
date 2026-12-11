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

## Tarea 2: ingesta de alertas (2026-12-10)

| Tema | Decisión | Motivo |
|---|---|---|
| Ficheros sustituidos | Además del tamaño y el inodo, se guardan los primeros 256 bytes leídos y se comparan en cada lectura. | `nids.fakedata` reescribe el mismo fichero: el inodo no cambia y, si el nuevo es más largo, el tamaño tampoco lo delata. |
| Validación de líneas | Con los esquemas de `contract/v1/`, incrustados al compilar. | Las mismas reglas que Python. Si cambia un esquema, hay que recompilar. |
| Líneas inválidas en el log | Se apuntan el fichero, la posición y la regla incumplida, nunca el contenido. | Las líneas reales pueden llevar datos de navegación. |
| Líneas vacías | Se saltan sin avisar. | Es lo que hace `nids.contract check`. |
| `last_data_ts` en `/health` | La hora más reciente del fichero actual; si se sustituye, empieza de nuevo. | Es el último dato leído, no el de una sesión anterior. |
| Crate añadido | `tempfile`, solo para los tests. | Permiso general para instalar lo necesario. |

## Tarea 3: API de alertas (2026-12-10)

Pendiente de que la revise frontend.

| Tema | Decisión | Motivo |
|---|---|---|
| Listas | `{items, page, page_size, total}`. La primera página es la 1; 50 elementos por defecto y 500 como máximo. | La documentación solo fija `page` y `page_size`. |
| Errores | `{error: {code, message}}`, con `invalid_request` (400), `not_found` (404), `method_not_allowed` (405) o `internal_error` (500). | El programa mira `code`; la persona lee `message`. |
| Rango de horas | `from` entra en el rango y `to` no. En `/alerts`, sin rango, salen todas. | Dos rangos seguidos no repiten nada, y no se oculta una alerta nueva por ser antigua. |
| Atacante → objetivo | `attackers` y `targets`: `total` y hasta 10 `ips`, sacados de los flujos. Si aún no han llegado, `total` sale de `peers` y la lista puede quedar vacía. | Un DDoS tiene varios atacantes y la alerta no los nombra. |
| Filtro `ip` | IP exacta, en la alerta o en sus flujos. | Encuentra también a los atacantes de un DDoS. |
| `flow_ids` | Solo en el detalle, no en la lista. | Pueden ser cientos por alerta. |
| `/api/docs` | Abierto sin sesión. El documento está en `/api/docs/openapi.json`. | El frontend genera sus tipos desde ahí, y no muestra datos. |
| Crates añadidos | `utoipa-axum` y `utoipa-swagger-ui`. | Documentan las rutas al registrarlas y sirven la página. |

## Tarea 4: autenticación (2026-12-11)

| Tema | Decisión | Motivo |
|---|---|---|
| Sesión | Caduca tras 12 horas sin uso. En la base solo se guarda su huella SHA-256. | Leer la tabla no permite entrar. |
| Cookie | `nids_session`, con `HttpOnly`, `SameSite=Strict` y `Path=/`. Sin `Secure` ni `Max-Age`. | El panel va por HTTP en el propio equipo, y la caducidad la lleva el servidor. El navegador puede olvidarla al cerrarse. |
| Intentos fallidos | Tras 5 seguidos, 15 minutos de espera (429 con `Retry-After`), también para la contraseña buena. La cuenta va en memoria. | Solo hay una cuenta. Quien ya había entrado no se ve afectado. |
| Cuenta | Una sola, garantizada por la base de datos. Contraseña de 12 caracteres como mínimo. | Es lo que pide el diseño. |
| `create-user --reset` | Solo con el nombre de la cuenta existente. Cambia la contraseña y cierra las sesiones. | Evita cambiar de cuenta por una errata. |
| Dos clases de 401 | `unauthenticated` (falta la sesión) e `invalid_credentials` (login incorrecto). | El frontend debe ir al login solo con la primera. |
| Crates añadidos | `sha2` y `getrandom`. | Huella y secreto de la sesión. |

## Tarea 5: avisos en directo y cambio de estado (2026-12-11)

| Tema | Decisión | Motivo |
|---|---|---|
| Alertas antiguas | Lo que ya está en el fichero al arrancar se guarda sin avisar. Solo se anuncia lo que llega después. | Arrancar no debe llenar el panel de avisos viejos. |
| Contenido del aviso | `alert.created` y `alert.updated` llevan la alerta entera, con la misma forma que en la lista. | El panel no tiene que pedirla aparte. |
| Flujos que llegan tarde | El aviso espera hasta unos 3 segundos a que estén los flujos de la alerta. | Vienen en otro fichero y dicen quién ataca. |
| Cortes del canal | Los avisos perdidos no se repiten: al conectar hay que volver a pedir la lista. | Evita guardar una cola por navegador. |
| Sesión y canal | Tenerlo abierto no renueva la sesión. Se comprueba cada 30 segundos y se corta si ya no vale. | Un panel olvidado no debe mantener la sesión para siempre. |
| Cambio de estado | De cualquiera a cualquiera. Repetir el actual no deja rastro, salvo que lleve nota. | Permite corregir errores. |
| Campos de más | `PATCH` y las notas rechazan con 400 los campos que no conocen. | Los datos del modelo no se pueden cambiar, y quien lo intente debe saberlo. |
| Notas | De 1 a 2000 caracteres, sin espacios alrededor. | Un límite razonable para un comentario. |
| Historial | `alert_event` tiene clave foránea a `alert`, y un disparador impide editar, borrar o vaciar la tabla. | Ni un error del backend puede reescribirlo. |
| Parada del backend | Con Ctrl-C corta las conexiones sin esperar a que terminen. | Los canales en directo no terminan nunca. |
| Crate añadido | `futures-util`. | Construir el canal de avisos. |

## Pendiente de decidir

Se pregunta al empezar cada tarea:

- **Tareas 6 y 7:** duplicados en DNS y concesiones, datos más viejos que la retención, totales por dispositivo, tráfico interno, IPv6, picos, dominios, router, historial de IPs, exportación, bases GeoIP y de fabricantes.
