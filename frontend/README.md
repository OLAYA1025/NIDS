# NIDS Monitor — Frontend

Panel web para el proyecto NIDS, construido con Angular standalone y SCSS.

## Estado de esta versión

**V2 — Página de Alertas funcional con datos de demostración.**

- Se conserva el layout oscuro, navegación y diseño responsive de V1.
- La página Alertas usa los ejemplos oficiales de `contract/v1/examples/alerts.jsonl` y `alerts.flows.jsonl` del repositorio NIDS.
- Incluye filtros por estado, clase, IP y fechas; detalle; resumen de indicadores; tabla de flujos; historial y notas locales; clasificación de operador; exportación JSONL de las alertas revisadas/falsas alarmas que coincidan con los filtros.
- Los cambios de estado y notas se mantienen solo mientras la aplicación está abierta. No se envían ni guardan en el backend.
- El inicio y el cierre de sesión son reales: los hace el backend (`src/app/core/auth.ts`). Sin sesión no se puede ver el panel.
- Los datos de las páginas siguen siendo de demostración. SSE, API de datos y persistencia todavía no están integrados.

## Requisitos

Usa una versión de Node.js compatible con la versión de Angular resuelta en `package-lock.json`.

## Ejecutar

```bash
npm ci
npm start
```

Abre `http://localhost:4200`.

El backend tiene que estar arrancado en `http://127.0.0.1:8080` y tener una cuenta creada: ver [backend/README.md](../backend/README.md). `proxy.conf.json` le manda las peticiones a `/api`, así que la cookie de sesión funciona sin configurar nada más.

## Próximo paso

Integrar la página con el endpoint real `GET /api/v1/alerts` cuando el backend publique su contrato OpenAPI, y trasladar cambios de estado/notas al backend (`PATCH /alerts/{id}` y `POST /alerts/{id}/notes`).

## Documentación del proyecto

Consulta `../docs/fase2/guia-frontend.md` y `../docs/superpowers/specs/2026-12-03-nids-phase2-design.md`. El diseño de fase 2 prevalece si hay diferencias.
