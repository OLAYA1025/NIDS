# NIDS Monitor — Frontend

Panel web para el proyecto NIDS, construido con Angular standalone y SCSS.

## Estado de esta versión

**Todas las páginas están conectadas al backend.**

- Se conserva el layout oscuro, navegación y diseño responsive de V1.
- Las alertas, sus flujos y su historial vienen del backend (`src/app/core/alerts-api.ts`), y las nuevas aparecen solas (`src/app/core/live-alerts.ts`).
- Incluye filtros por estado, clase, IP y fechas; detalle; resumen de indicadores; tabla de flujos; historial y notas; clasificación de operador; exportación JSONL de las alertas revisadas y las falsas alarmas (solo cuentan los filtros de fecha).
- Los cambios de estado y las notas se guardan en el backend.
- El inicio y el cierre de sesión son reales: los hace el backend (`src/app/core/auth.ts`). Sin sesión no se puede ver el panel.
- Resumen, Tráfico, Destinos externos y Dispositivos muestran el rango elegido arriba (`src/app/core/time-range.ts`) y se actualizan cada minuto (`src/app/core/range-data.ts`). Alertas no lo usa, porque tiene sus propios filtros de fecha.
- Los países, las redes (ASN) y los fabricantes salen como desconocidos si el backend no tiene sus bases: ver [backend/README.md](../backend/README.md).

## Requisitos

Usa una versión de Node.js compatible con la versión de Angular resuelta en `package-lock.json`.

## Ejecutar

```bash
npm ci
npm start
```

Abre `http://localhost:4200`.

El backend tiene que estar arrancado en `http://127.0.0.1:8080` y tener una cuenta creada: ver [backend/README.md](../backend/README.md). `proxy.conf.mjs` le manda las peticiones a `/api`, así que la cookie de sesión funciona sin configurar nada más.

## Próximo paso

Lo que pide el diseño y todavía no está: ver «Pendiente» en [docs/FRONTEND-HANDOFF.md](docs/FRONTEND-HANDOFF.md).

## Documentación del proyecto

Consulta `../docs/fase2/guia-frontend.md` y `../docs/superpowers/specs/2026-12-03-nids-phase2-design.md`. El diseño de fase 2 prevalece si hay diferencias.
