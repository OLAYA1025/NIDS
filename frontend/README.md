# NIDS Monitor — Frontend

Panel web para el proyecto NIDS, construido con Angular standalone y SCSS.

## Estado de esta versión

**V2 — Página de Alertas funcional con datos de demostración.**

- Se conserva el layout oscuro, navegación y diseño responsive de V1.
- La página Alertas usa los ejemplos oficiales de `contract/v1/examples/alerts.jsonl` y `alerts.flows.jsonl` del repositorio NIDS.
- Incluye filtros por estado, clase, IP y fechas; detalle; resumen de indicadores; tabla de flujos; historial y notas locales; clasificación de operador; exportación JSONL de las alertas revisadas/falsas alarmas que coincidan con los filtros.
- Los cambios de estado y notas se mantienen solo mientras la aplicación está abierta. No se envían ni guardan en el backend.
- Las demás páginas siguen siendo placeholders. Login, SSE, autenticación, API real y persistencia todavía no están integrados.

## Requisitos

Usa una versión de Node.js compatible con la versión de Angular resuelta en `package-lock.json`.

## Ejecutar

```bash
npm ci
npm start
```

Abre `http://localhost:4200`.

## Próximo paso

Integrar la página con el endpoint real `GET /api/v1/alerts` cuando el backend publique su contrato OpenAPI, y trasladar cambios de estado/notas al backend (`PATCH /alerts/{id}` y `POST /alerts/{id}/notes`).

## Documentación del proyecto

Consulta `../docs/fase2/guia-frontend.md` y `../docs/superpowers/specs/2026-12-03-nids-phase2-design.md`. El diseño de fase 2 prevalece si hay diferencias.
