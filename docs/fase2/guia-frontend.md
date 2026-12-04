# Guía del frontend del panel

Esta guía es para el compañero que construye el panel web y no ha visto el proyecto. El proyecto es un NIDS (*Network Intrusion Detection System*, detector de intrusiones en red): el PC del usuario hace de router Wi-Fi para una pequeña red de laboratorio, un programa en Python vigila el tráfico con un modelo de deep learning y escribe una alerta cuando ve un ataque. Otro compañero hace el backend en Rust, que guarda esos datos en PostgreSQL y los ofrece por una API HTTP. Tu parte es el **frontend**: un panel en Angular para el responsable de seguridad de la red, que ve las alertas en tiempo real, las marca como revisadas o falsa alarma, y consulta estadísticas del tráfico. No necesitas el laboratorio ni saber deep learning.

## Qué leer antes de empezar

1. [README.md](../../README.md): qué es el proyecto y el mapa del repositorio.
2. El diseño de esta fase, [docs/superpowers/specs/2026-12-03-nids-phase2-design.md](../superpowers/specs/2026-12-03-nids-phase2-design.md), apartados "Frontend" y "Backend" (sobre todo la tabla de endpoints). Si esta guía y el diseño chocan, gana el diseño.
3. El apartado "Términos que vas a leer" y el paso 8 ("Leer las alertas") de [docs/runbook-live-validation.md](../runbook-live-validation.md), para entender clase, atacante, objetivo y confianza, y por qué una alerta llega con unos 15 a 30 s de retraso. Abajo hay un resumen.
4. [guia-backend.md](guia-backend.md), por encima: qué hace el backend y qué endpoints ofrece.
5. Cuando el backend esté en marcha, su documentación de la API en `http://127.0.0.1:8080/api/docs`.
6. [guia-git.md](guia-git.md): cómo trabajar con ramas y Pull Requests.

## Pila propuesta

La elección de Angular es del equipo. Las piezas concretas son una propuesta:

- **Angular reciente** con componentes *standalone* (cada componente declara sus dependencias, sin módulos `NgModule`) y enrutado (`Router`, una URL por página).
- **`HttpClient`** con un *interceptor* (una función que pasa por todas las peticiones): si el backend responde 401 (sin sesión), lleva a la página de inicio de sesión, y trata los demás errores en un solo sitio. La cookie de sesión la manda el navegador solo, porque las peticiones van al mismo origen a través del proxy.
- **`EventSource`**, la API del navegador para el canal SSE (*Server-Sent Events*: una conexión que el servidor mantiene abierta para enviar avisos) del backend.
- **ECharts con ngx-echarts** para las gráficas: maneja bien series temporales largas, zoom y mapas de países.
- **Tipos generados desde el OpenAPI** del backend (el documento que describe la API), por ejemplo con `openapi-typescript`. Así, si un campo cambia en la API, el frontend falla al compilar en vez de fallar en el navegador.
- **Proxy de desarrollo de Angular** (`proxy.conf.json`): manda `/api` al backend en `http://127.0.0.1:8080`. La página y la API parecen el mismo origen, así que la cookie funciona sin configurar CORS (las reglas del navegador para peticiones a otro dominio).

Para crear el esqueleto, mira [frontend/README.md](../../frontend/README.md).

## Elementos comunes a todas las páginas

- Barra de navegación: Resumen, Alertas, Tráfico, Destinos externos y Dispositivos.
- Contador de alertas nuevas siempre visible, actualizado por SSE (`/stream`).
- Selector de rango: 1 h, 24 h, 7 días y 30 días; por defecto 24 h. Se conserva al cambiar de página (por ejemplo, en la URL o en un servicio compartido).
- Botón de salir.
- Un aviso visible si `/health` indica que no llegan datos (el detector lleva rato sin escribir).
- Las horas llegan en UTC (`2026-12-03T18:20:05.123Z`); se muestran en la hora local.

## Páginas

Estructura aprobada por el usuario. Los endpoints llevan el prefijo `/api/v1`.

| Página | Contenido | Endpoints |
|---|---|---|
| 0. Inicio de sesión | Usuario y contraseña. | `/auth/*` |
| 1. Resumen | Tarjetas (alertas nuevas, ataques en el rango, tráfico total, dispositivos activos), gráfico de tráfico con picos marcados y alertas como puntos, lista de las últimas alertas en directo y top 5 de hosts. | `/overview`, `/traffic/series`, `/alerts`, `/stream`, `/traffic/top-hosts` |
| 2. Alertas | Lista con filtros (estado, clase, IP, fechas) y columnas hora, clase, atacante → objetivo, puertos, flujos, confianza y estado. Detalle con los datos del modelo en solo lectura, botones "Marcar revisada" y "Falsa alarma", nota opcional, historial y tabla de flujos. Botón "Exportar". | `/alerts*`, `/stream` |
| 3. Tráfico | Gráfico grande de bytes y paquetes, subida y bajada, con los picos y su hora. Top de hosts y top de conversaciones. | `/traffic/*` |
| 4. Destinos externos | Top de países (barras o mapa), de ASN y de dominios (consultas y nº de dispositivos). | `/destinations/*` |
| 5. Dispositivos | Inventario (IP, MAC, fabricante, hostname, última vez visto, volumen). Detalle con su gráfico de tráfico, conversaciones, dominios y alertas en las que aparece. | `/devices*` |

Detalles que conviene saber:

- **Picos.** Un pico es un intervalo cuyo tráfico supera la media del rango más 2 desviaciones típicas. Lo calcula el backend y viene marcado en `/traffic/series`; el frontend solo lo dibuja.
- **ASN** (*Autonomous System Number*): la red de la empresa a la que pertenece una IP, por ejemplo Google o Cloudflare.
- **Fabricante "aleatoria".** Muchos móviles inventan una MAC al azar para no ser rastreados; el backend la marca como aleatoria y no tiene fabricante. Si falta la base de datos de fabricantes o de países, el backend devuelve "desconocido".
- **Atribución de DB-IP.** Si el backend usa la base gratuita DB-IP Lite para países y ASN, su licencia obliga a mostrar un enlace a <https://db-ip.com> (por ejemplo, "IP Geolocation by DB-IP") en las páginas que enseñan esos datos: Destinos externos y el detalle de un dispositivo.
- **Dominios incompletos.** El DNS cifrado (DoT y DoH) no se ve, así que el top de dominios no incluye a los dispositivos que lo usan. Conviene decirlo con una nota en la página.
- **Exportar** descarga en JSONL (un objeto JSON por línea) las alertas revisadas y las falsas alarmas del rango, que servirán para mejorar el modelo en una fase posterior.

## Vocabulario de las alertas

El panel usa los mismos términos que el runbook:

- **Flujo**: una conversación entre dos equipos (quién habló con quién, cuántos paquetes y bytes, cuánto duró). El detector no mira paquetes sueltos, mira flujos.
- **Clase** (`label`): el tipo de ataque. `PortScan` (escaneo de puertos: probar muchos puertos para ver qué servicios hay), `DoS` (denegación de servicio: saturar un servicio desde un equipo), `DDoS` (denegación de servicio distribuida: varios atacantes contra un mismo equipo) y `FuerzaBruta` (probar muchas contraseñas contra un servicio, como SSH).
- **Confianza**: un número de 0 a 1 que dice cuánta seguridad tiene el modelo. Una alerta muestra la media de sus flujos. Se puede mostrar como porcentaje.
- **Alerta por flujo**: el modelo marca un flujo concreto como ataque. Son los "flujos" del detalle de una alerta.
- **Alerta agregada**: un ataque. Junta muchas alertas por flujo de la misma clase en poco tiempo (20 flujos en 60 s, o 10 en 120 s para `FuerzaBruta`). Es lo que lista la página de Alertas.
- **Atacante y objetivo**: el atacante es el *cliente* de la conexión, el extremo que usa un puerto alto temporal (*puerto efímero*). El objetivo es el otro extremo, con un puerto de servicio (80, 22, 2222...). En una alerta con `role` = `origen`, `ip` es el atacante y `target` (si viene) el objetivo. Con `role` = `destino` (típico de `DDoS`), `ip` es el objetivo y hay varios atacantes; `peers` dice cuántos. La columna "atacante → objetivo" sale de ahí.
- **Retraso**: el detector evalúa una conexión cuando lleva 15 s sin actividad (el *idle timeout*). Por eso una alerta llega unos 15 a 30 s después del ataque. No es un fallo del panel.
- **Estados**: `nueva` (recién llegada), `revisada` (alguien la ha mirado y es un ataque) y `falsa_alarma` (el tráfico era normal). Los datos del modelo nunca se editan; solo cambia el estado y se añaden notas.

## Cómo trabajar antes de que exista el backend

No hace falta esperar al backend:

1. Mira la tabla de endpoints de [guia-backend.md](guia-backend.md) y los ejemplos de datos de [contract/v1/examples/](../../contract/v1/examples/) (por ejemplo, `alerts.jsonl` tiene alertas inventadas con la forma real) para saber qué campos llegarán.
2. Crea respuestas de ejemplo en JSON para los endpoints que necesites (por ejemplo `GET /api/v1/alerts`) y sírvelas con un *mock*: un servidor falso que devuelve esas respuestas fijas. Puede ser un `HttpInterceptor` de Angular que responde desde ficheros en `src/assets/mock/`, o una herramienta como `json-server`. Ponte de acuerdo con el compañero de backend en la forma exacta de las respuestas y escríbela en el Pull Request.
3. Cuando el backend publique su OpenAPI en `/api/docs`, genera los tipos desde ahí y cambia el *mock* por el proxy hacia el backend real. El orden sugerido al backend deja listo pronto `GET /alerts`, así que la página de Alertas es un buen primer paso.

Para probar contra el backend real con datos inventados en tu PC (sin laboratorio), sigue "Cómo arrancar con datos de prueba" en [guia-backend.md](guia-backend.md). Con `nids.fakedata --live` aparecen alertas nuevas en directo, útil para probar el contador y el SSE. A `--speed` alto, cada DDoS da primero una alerta con `role: "destino"` y después una alerta con `role: "origen"` por cada atacante; con `--speed 1` (y en los datos por lotes) solo sale la de `destino`.

## Orden sugerido de las primeras tareas

1. Esqueleto (`ng new`), enrutado y barra de navegación con páginas vacías.
2. Página de Alertas (lista y detalle) contra el *mock* o `GET /alerts`.
3. Inicio de sesión e *interceptor* del 401.
4. Contador de alertas nuevas y lista en directo con `EventSource`.
5. Resumen y Tráfico con ECharts.
6. Destinos externos y Dispositivos.

## Seguridad

- El panel solo habla con el backend en `127.0.0.1`. No se publica en Internet.
- No guardes la contraseña ni la sesión en `localStorage`: la sesión va en una cookie `HttpOnly` que pone el backend.
- No subas a git datos reales (capturas de pantalla con IPs, MACs o dominios reales del laboratorio incluidas) ni ficheros `.env`.
