# Plan: legibilidad y build del panel (frontend)

Origen: revisión del frontend (commits `24c9309..5c0d9e0`), informe en `.superpowers/sdd/frontend-review.md` del repositorio principal (`/home/olaya1025/Projects/NIDS/.superpowers/sdd/frontend-review.md`, fuera de git). Hallazgos que cubre este plan: I1, I5, I6, I7, M9 y el contraste.

Spec: `docs/fase2/guia-frontend.md` y `docs/superpowers/specs/2026-12-03-nids-phase2-design.md` (manda el diseño). Contrato: `docs/fase2/contrato.md`.

Fuera de alcance: convertir Resumen, Tráfico, Destinos y Dispositivos en páginas con servicios (I2, I3, I4), accesibilidad del panel de detalle (M5) y el resto de Minor. No se rediseña nada: mismo aspecto, letra más grande y legible.

## Global Constraints

- Trabajo solo en `frontend/`. Comandos desde `frontend/`: `npx ng build` (configuración de producción por defecto), `npx ng test --watch=false`.
- Al terminar cada tarea, `npx ng build` y `npx ng test --watch=false` deben pasar sin errores.
- Commits pequeños con prefijo `feat:`, `fix:`, `chore:` o `docs:`.
- Ningún dato real del laboratorio en git (IPs, MACs, dominios reales).
- El panel solo habla con el backend en `127.0.0.1`: ninguna petición a terceros (CDN, Google Fonts).
- Tamaño mínimo de letra: 12 px (`0.75rem`), también en las media queries de móvil.

## Task 1: Build de producción y fuentes locales

Archivos: `frontend/angular.json`, `frontend/src/styles.scss`, `frontend/package.json`, `frontend/package-lock.json`, `frontend/src/app/features/alerts/alerts.ts`.

1. Fuentes locales: quitar el `@import url('https://fonts.googleapis.com/...')` de `src/styles.scss:1`. Instalar `@fontsource/dm-sans` y `@fontsource/manrope` (`npm install @fontsource/dm-sans @fontsource/manrope`) e importar los pesos que se usan hoy (DM Sans 400, 500, 600, 700; Manrope 400, 500, 600, 700, 800), por ejemplo añadiendo los CSS a `styles` en `angular.json` o con `@import` desde `node_modules` en `styles.scss`. Mantener las mismas `font-family` que usa hoy el panel.
2. Presupuesto: subir `anyComponentStyle` en `angular.json` a `maximumWarning: "16kB"`, `maximumError: "24kB"`. Motivo: `alerts.scss` ocupa ~14 kB porque contiene los estilos de la tabla y del panel de detalle; dividirlo es una refactorización fuera de este plan.
3. Aviso NG8113: quitar `DecimalPipe` de los imports de `alerts.ts` si no se usa (líneas 1 y 41).
4. Verificación: `npx ng build` termina sin errores ni avisos NG8113; `grep -r googleapis frontend/src` y el build de salida (`dist/`) no contienen `fonts.googleapis.com` ni `fonts.gstatic.com`.

## Task 2: Escala tipográfica en rem y contraste

Archivos: `frontend/src/styles.scss` y todos los estilos de `frontend/src/app/**` (`*.scss` y estilos en línea en `*.ts`: `traffic.ts`, `destinations.ts`, `devices.ts`). No tocar `src/app/app.html` (código muerto) ni `shared/components/page-placeholder/*` (sin uso).

1. Definir en `:root` de `styles.scss`:

| Variable | Valor | Uso | Sustituye a |
|---|---|---|---|
| `--fs-xs` | `0.75rem` | Mínimo absoluto: cabeceras de tabla en mayúsculas, pastillas, etiquetas de ejes, pies, eyebrows | 7, 8 y 9 px |
| `--fs-sm` | `0.8125rem` | Celdas de tabla, campos de formulario, etiquetas de filtro, botones, IPs y puertos | 10 y 11 px |
| `--fs-md` | `0.875rem` | Párrafos, descripciones, avisos, menú lateral | 12 y 13 px |
| `--fs-lg` | `1rem` | Títulos de panel (`h2`) y de sección del detalle (`h3`) | 14 a 16 px |
| `--fs-xl` | `1.25rem` | Título del detalle, cifras de tarjetas pequeñas | 17 a 22 px |
| `--fs-2xl` | `1.75rem` | Cifras de las tarjetas de resumen | 23 a 28 px |
| `--fs-3xl` | `2rem` | `h1` de página | 29 px o más |

2. Sustituir cada `font-size` en px (y el tamaño dentro del atajo `font:`) por la variable de su fila. En las media queries de móvil, nunca por debajo de `var(--fs-xs)`.
3. En textos en mayúsculas con `letter-spacing`, máximo `0.06em`.
4. Contraste: definir `--text-secondary: #8798af` en `:root` y usarlo en todo texto auxiliar cuyo color tenga menos contraste que 4.5:1 con su fondo. La lista de combinaciones que fallan está en la sección "Contraste" del informe de revisión (14 filas, más las 4 que "rozan el límite"). Los placeholders de campos (`::placeholder`) también pasan a `--text-secondary`.
5. Al crecer la letra, revisar que tablas y panel lateral no se rompan: el `min-width` de la tabla de alertas y el ancho del panel de detalle pueden ajustarse; las tablas pueden tener scroll horizontal en pantallas estrechas.
6. Verificación: `grep -rnE "font-size:\s*[0-9.]+px" frontend/src/app frontend/src/styles.scss` sin resultados (salvo `app.html` y `page-placeholder`); ningún tamaño final inferior a 12 px; `npx ng build` y `npx ng test --watch=false` pasan.

## Task 3: "Múltiples destinos" con un solo destino

Archivos: `frontend/src/app/features/alerts/alerts.ts`, test nuevo `frontend/src/app/features/alerts/alerts.spec.ts`.

Error: `target()` (`alerts.ts:84`) devuelve `'Múltiples destinos'` cuando `role === 'origen'` y no hay `target`, aunque `peers === 1`.

Comportamiento correcto para `role === 'origen'`:
- Si `alert.target` existe, devolverlo.
- Si no, y todos los flujos de la alerta (los que muestra el panel de detalle) tienen el mismo `dst_ip`, devolver esa IP.
- Si no, y `peers === 1`: `'1 destino'`.
- Si no: `` `${peers} destinos` ``.

`role === 'destino'` no cambia (devuelve `alert.ip`). El subtítulo "N destino(s) relacionado(s)" de la tabla debe ser coherente con lo anterior (singular y plural correctos).

TDD con vitest (`npx ng test --watch=false`): primero los tests (uno por rama: target presente, flujos con un solo `dst_ip`, `peers === 1` sin flujos, `peers > 1`), verlos fallar, después el código.
