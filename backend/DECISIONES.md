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

## Tarea 6: tráfico y resumen (2026-12-11)

| Tema | Decisión | Motivo |
|---|---|---|
| Cuándo se resume | Al guardar cada flujo, en la misma transacción. El diseño hablaba de una tarea periódica. | Los resúmenes siempre cuadran con los flujos y ninguno cuenta dos veces. |
| Tabla de resúmenes | Una sola, `traffic_summary`, por conversación y con una columna `step` (`minute` u `hour`). El total, los hosts y los destinos se suman al consultarla. El diseño hablaba de una tabla para cada cosa. | No hay cuatro copias que puedan desajustarse. Con 7 días de datos inventados, cada consulta tarda menos de 0,4 s. |
| Reparto entre minutos | Se redondea lo acumulado, no cada trozo. | Las partes suman justo los bytes del flujo. |
| Horas imposibles | Un flujo que acaba antes de empezar o dura más de una hora va entero al minuto en que acaba. | nfstream los corta a los 2 minutos: es un dato roto. |
| Flujos de más de 7 días | No se cargan, y el log dice cuántos. | Es su plazo de retención. Releer un fichero viejo volvería a sumar flujos ya borrados. |
| Subida y bajada | Sube lo que sale de la red. Entre dos equipos de la red (o dos de fuera), sube lo que envía quien inicia. El total cuenta cada flujo una vez. | En `/traffic/top-hosts` cada equipo ve lo suyo, así que su suma puede superar al total. |
| Multicast y broadcast | Fuera de todos los resúmenes. | Lo pide el diseño para el total y el gráfico. |
| Subred | `NIDS_LAN_SUBNET`, por defecto `192.168.50.0/24`. Se aplica al consultar. | Cambiarla reclasifica también lo antiguo. |
| Rango por defecto | Las últimas 24 horas. Los intervalos que el rango corta van enteros. | El mismo que el panel. |
| Minutos u horas | Minutos hasta 8 días de rango y horas para más, o si el rango empieza hace más de 30 días. | Los 7 días del panel van por minutos, con margen. |
| `/traffic/series` | No pagina. Como mucho, 20 000 intervalos. | Los picos dependen de todo el rango. |
| Picos | Sobre subida más bajada. Un intervalo vacío cuenta como 0. | Es la definición del diseño. |
| Duración de una conversación | Suma de lo que duran sus flujos. Si hay varios a la vez, puede superar al rango. | El diseño no lo concreta. Por confirmar con frontend. |
| Alertas nuevas en `/overview` | Todas las que están sin mirar, sea cual sea el rango. | Es el contador que el panel tiene siempre a la vista. |
| Ataques en `/overview` | Alertas del rango, sin las falsas alarmas. | |
| Dispositivos activos | IPs de la red que han enviado algo, sin el router (la primera de la subred). | Una IP que solo recibe puede no existir: es lo que deja un escaneo. |

## Tarea 7a: DNS, dispositivos y limpieza (2026-12-11)

| Tema | Decisión | Motivo |
|---|---|---|
| Duplicados en DNS | Una consulta es su hora, cliente, nombre y tipo. Dos líneas con eso igual cuentan como una. | El contrato no les da identificador y los ficheros se releen. |
| Concesiones DHCP | No se guarda cada línea: actualizan el inventario por la hora del dato. | Releerlas no cambia nada, llegue antes este fichero o el del tráfico. |
| DNS de más de 7 días | No se carga, como el tráfico. | Es su plazo de retención. |
| Nombres raros | Se salta la línea si un nombre de equipo o dominio lleva un carácter nulo o pasa de 255 bytes. | Los elige quien se conecta, y no deben poder atascar la ingesta. |
| Qué es un dispositivo | Una MAC con una IP de la subred que tiene concesión o ha enviado algo. El router no cuenta. | Quien solo recibe puede no existir: es lo que deja un escaneo. Un equipo con IP fija no tiene concesión. |
| Bytes del dispositivo | Se acumulan desde que se vio y no bajan con la limpieza. Sin multicast ni broadcast. | Cuadran con `/traffic`. |
| Tráfico de cada dispositivo | `traffic_summary` guarda también las MACs. | Si una IP cambia de manos, no se mezclan, ni dentro de la misma hora. |
| IP de alertas y DNS | `device_ip` guarda de quién es cada IP y desde cuándo, hasta que la usa otro. | Esos datos solo traen la IP. |
| Última vez visto | La del último flujo o concesión. | Al arrancar, el colector repite las concesiones vigentes, así que puede adelantarse a la real. |
| Fabricante | `vendor` es `null` hasta la tarea 7b. `random_mac` marca las MAC inventadas. | Falta autorizar la descarga de la lista. |
| `from` y `to` en `/devices` | Sin ellos salen todos. Con ellos, los vistos en ese periodo. | Es un inventario, no una medida del rango. |
| Dominios | Cuentan todas las consultas, de cualquier tipo y resultado, sin distinguir mayúsculas. | |
| Limpieza | Al arrancar y cada 24 horas. Si falla, se reintenta a los 10 minutos. | |
| Migración `0007` | Vacía el tráfico y lo vuelve a leer del fichero. | Lo ya resumido no tenía las MACs. |

## Tarea 7b: destinos, fabricantes y exportación (2026-12-11)

| Tema | Decisión | Motivo |
|---|---|---|
| Bases de países, ASN y fabricantes | No se descargan ni se versionan. Si falta una o está rota, se avisa en el log y sus datos salen a `null`. | Nadie ha autorizado la descarga, y el panel debe funcionar sin ellas. |
| Tabla `ip_info` | No existe, aunque el diseño la cita. El país y el ASN se buscan al consultar. | Buscar en la base local es inmediato, y cambiar de base corrige también lo antiguo. |
| Destino externo | Una IP fuera de la subred que no sea privada, local, multicast ni broadcast, en IPv4 o IPv6. | Las demás no están en Internet. |
| Orden | Países y ASN por bytes, dominios por número de consultas. Lo desconocido va junto en un grupo. | |
| Nombre del país | En español si la base lo trae; si no, en inglés. | |
| Dispositivos por dominio | Por MAC, o por IP si no está en el inventario. | Un equipo que cambia de IP cuenta una vez. |
| Lista de fabricantes | Se admiten `oui.csv` y `oui.txt` del IEEE, y `manuf` de Wireshark. Gana el prefijo más largo. Una MAC inventada no tiene fabricante. | Son los que cita el diseño. |
| Exportación | Una alerta por línea, de la más antigua a la más nueva: lo de `/alerts/{id}` más `related_flows` y `events`. Solo las revisadas y las falsas alarmas. Sin fechas, todas. | Son etiquetas para reentrenar el modelo. |
| Privacidad de la exportación | Lleva las notas y el nombre de usuario. | Se descarga en el navegador y no se envía a ningún sitio. |
| Crate añadido | `maxminddb`. | Leer las bases `.mmdb`. |

## Pendiente de decidir

- **Descarga de las bases:** falta que la persona la autorice o la haga.
