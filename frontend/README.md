# NIDS Monitor — Frontend

Frontend Angular del panel de monitorización de seguridad de red (NIDS).

## Requisitos

- Node.js compatible con la versión de Angular del proyecto.
- npm.
- Angular CLI no es obligatorio instalarlo globalmente: se puede ejecutar con `npx ng`.

## Desarrollo local

Desde esta carpeta:

```bash
npm install
npm start
```

La aplicación estará disponible en `http://localhost:4200`.

Para compilar:

```bash
npm run build
```

## Estado de esta versión

Esta primera versión implementa la estructura visual y el enrutamiento:

- Inicio de sesión (interfaz preparada; autenticación aún no conectada).
- Resumen.
- Alertas.
- Tráfico.
- Destinos externos.
- Dispositivos.
- Layout compartido con navegación lateral, selector de rango y aviso de integración pendiente.

Las páginas de monitorización muestran estados de preparación, no datos ficticios presentados como información real.

## Documentación del proyecto

La guía funcional y técnica está en [`../docs/fase2/guia-frontend.md`](../docs/fase2/guia-frontend.md). El diseño de Fase 2 tiene prioridad si existe alguna diferencia con la guía.

## Próximas etapas

1. Implementar la página de Alertas con mocks basados en `contract/v1/examples/`.
2. Integrar el contrato de la API y los tipos generados desde OpenAPI.
3. Conectar autenticación, manejo de sesión y SSE.
4. Implementar estadísticas, tráfico, destinos y dispositivos.
