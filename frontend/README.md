# NIDS Monitor — Frontend

Panel web para el proyecto NIDS, construido con Angular standalone y SCSS.

## Estado de esta versión

**Inicio de sesión y página de Alertas conectados al backend. Las demás páginas, con datos de demostración.**

- Se conserva el layout oscuro, navegación y diseño responsive de V1.
- Las alertas, sus flujos y su historial vienen del backend (`src/app/core/alerts-api.ts`), y las nuevas aparecen solas (`src/app/core/live-alerts.ts`).
- Incluye filtros por estado, clase, IP y fechas; detalle; resumen de indicadores; tabla de flujos; historial y notas; clasificación de operador; exportación JSONL de las alertas revisadas y las falsas alarmas (solo cuentan los filtros de fecha).
- Los cambios de estado y las notas se guardan en el backend.
- El inicio y el cierre de sesión son reales: los hace el backend (`src/app/core/auth.ts`). Sin sesión no se puede ver el panel.
- Resumen, Tráfico, Destinos externos y Dispositivos siguen con datos de demostración.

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

Conectar Resumen, Tráfico, Destinos externos y Dispositivos con la API (`http://127.0.0.1:8080/api/docs/`).

## Documentación del proyecto

Consulta `../docs/fase2/guia-frontend.md` y `../docs/superpowers/specs/2026-12-03-nids-phase2-design.md`. El diseño de fase 2 prevalece si hay diferencias.
