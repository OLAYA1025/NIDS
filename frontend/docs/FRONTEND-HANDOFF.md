# NIDS Monitor — guía de entrega e integración del frontend

## Estado de esta versión

V3 es una entrega de interfaz frontend. Todas las páginas están conectadas al backend a través del proxy de `proxy.conf.mjs`. Ya no quedan datos de demostración en el código.

## Stack y ejecución

- Angular standalone + TypeScript + SCSS.
- Angular Router para las rutas.
- FormsModule para búsquedas y filtros locales.
- No se requiere instalar librerías de gráficos adicionales: los gráficos de resumen y tráfico están dibujados con SVG/CSS.
- `npm ci` para instalar dependencias y `npm start` para desarrollo local.

## Vistas y rutas

| Ruta | Componente | Responsabilidad |
|---|---|---|
| `/overview` | `features/overview/overview.ts` | KPIs, actividad con las alertas marcadas, distribución, equipos con más tráfico y alertas recientes |
| `/alerts` | `features/alerts/alerts.ts` | Listado, filtros, detalle, estado, notas, historial y exportación JSONL |
| `/traffic` | `features/traffic/traffic.ts` | Volumen, paquetes, velocidad, equipos con más tráfico y conversaciones principales |
| `/destinations` | `features/destinations/destinations.ts` | Países, ASN, dominios y búsqueda local |
| `/devices` | `features/devices/devices.ts` | Inventario, alertas de cada equipo y búsqueda/filtro local |
| `/devices/:mac` | `features/device/device.ts` | Un dispositivo: tráfico, conversaciones, dominios, alertas e IPs que ha tenido |

## De dónde sale cada dato

- `src/app/core/alerts-api.ts`: alertas. `src/app/core/live-alerts.ts`: avisos en directo (SSE).
- `src/app/core/network-api.ts`: resumen, tráfico, destinos y dispositivos.
- `src/app/core/time-range.ts`: el rango de la barra de arriba. `src/app/core/range-data.ts` pide los datos de ese rango, los repite cada minuto y sabe si han fallado.
- `src/app/shared/traffic-chart/`: el gráfico de Resumen y Tráfico. Junta los intervalos del backend para dibujarlos; los picos los marca el backend.

## Qué se quitó al conectar

La maqueta mostraba datos que la API no da:

- Resumen: la comparación con el periodo anterior y la gravedad (alta o media) de las alertas.
- Tráfico: los puertos, el protocolo, los paquetes y el estado de cada conversación, y el número total de flujos. En su lugar están los flujos y los bytes de cada conversación y el número de conversaciones.
- Destinos externos: la categoría y la clasificación de los dominios.
- Dispositivos: el tipo y el estado de cada equipo. En su lugar se filtra por si se ha visto en el periodo.

## Pendiente

- `/devices/{mac}/alerts` tarda unos 0,75 s por equipo con 72 alertas y 11 000 flujos de alerta. Por eso Dispositivos enseña primero el inventario y después cuenta las alertas. El arreglo está en la consulta del backend.

## Contrato funcional que debe respetarse

- Clases de alerta esperadas: `PortScan`, `DoS`, `DDoS`, `FuerzaBruta`.
- Confianza en rango `0..1`.
- `role=origen`: la IP de la alerta identifica el origen.
- `role=destino`: la IP identifica el destino (caso típico de DDoS); puede haber múltiples orígenes.
- Los datos del modelo/detector son de solo lectura. Solo estado y notas deben ser mutables desde la interfaz, según permisos.
- Tiempos en UTC en el contrato; presentación en hora local del navegador.
- Los picos deben venir calculados por backend, no inferirse en el frontend.

## Instrucción breve para una IA que reciba el backend

> Revisa `docs/FRONTEND-HANDOFF.md` y el frontend Angular existente antes de modificarlo. El objetivo es conectar el backend implementado a las vistas actuales, no rediseñar ni reemplazar la interfaz. Primero inspecciona el OpenAPI real y compáralo con los modelos y contratos esperados. Crea servicios tipados en `src/app/core/`, configura `HttpClient` e interceptor según la autenticación real, reemplaza gradualmente los datos de demostración por respuestas reales y conserva los estados de carga, vacío y error. Integra SSE solo según el contrato real del backend. No inventes endpoints ni campos; documenta cualquier incompatibilidad y solicita aclaración cuando falte el contrato. Mantén las etiquetas de demostración hasta que cada vista esté conectada y validada con datos reales. No alteres el backend para adaptarlo a suposiciones del frontend.
