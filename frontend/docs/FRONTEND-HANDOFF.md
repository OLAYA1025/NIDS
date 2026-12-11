# NIDS Monitor — guía de entrega e integración del frontend

## Estado de esta versión

V3 es una entrega de interfaz frontend. El inicio de sesión ya está conectado al backend (`src/app/core/auth.ts`, con el proxy de `proxy.conf.json`). Lo demás no: no hay SSE, persistencia ni datos reales. Los indicadores, gráficos, dominios, dispositivos y flujos que aparecen en pantalla son datos de demostración y no representan actividad real.

## Stack y ejecución

- Angular standalone + TypeScript + SCSS.
- Angular Router para las rutas.
- FormsModule para búsquedas y filtros locales.
- No se requiere instalar librerías de gráficos adicionales: los gráficos de resumen y tráfico están dibujados con SVG/CSS.
- `npm ci` para instalar dependencias y `npm start` para desarrollo local.

## Vistas y rutas

| Ruta | Componente | Responsabilidad |
|---|---|---|
| `/overview` | `features/overview/overview.ts` | KPIs, actividad, distribución y alertas recientes |
| `/alerts` | `features/alerts/alerts.ts` | Listado, filtros, detalle, estado, notas, historial y exportación JSONL local |
| `/traffic` | `features/traffic/traffic.ts` | Volumen, paquetes, flujos y conversaciones principales |
| `/destinations` | `features/destinations/destinations.ts` | Países, ASN, dominios y búsqueda local |
| `/devices` | `features/devices/devices.ts` | Inventario, estado y búsqueda/filtro local |

## Datos de demostración

- Alertas: `features/alerts/data/alerts-demo.ts`.
- Resumen, tráfico, destinos y dispositivos: datos declarados en sus respectivos componentes.
- Los filtros y cambios de estado de Alertas son locales a la sesión. No se guardan en servidor ni sobreviven al recargar.
- No usar estos valores como evidencia, métricas operativas o prueba del detector.

## Puntos de integración previstos

Cuando el backend esté disponible, sustituir las fuentes locales por servicios Angular bajo `src/app/core/` (por ejemplo `alerts-api.service.ts`, `traffic-api.service.ts`, `devices-api.service.ts`) y definir modelos compartidos en `src/app/core/models/`. Mantener los componentes como capa de presentación y evitar llamadas HTTP directamente desde las plantillas.

Antes de conectar, el equipo debe confirmar y compartir:

1. OpenAPI/Swagger definitivo y versión de `/api/v1`.
2. Esquemas exactos de respuestas, paginación, filtros y errores.
3. Convención de fechas (se recomienda ISO 8601 UTC) y unidades de tráfico.
4. Autenticación, expiración de sesión y permisos por rol.
5. Contrato de SSE: URL, eventos, payload, reconexión y heartbeat.
6. Semántica de `role=origen` / `role=destino`, estados mutables y campos de notas.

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
