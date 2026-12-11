# Generador del PDF del informe

Convierte `docs/informe-proyecto.md` (con sus figuras de `docs/informe/figuras/`) en `docs/informe-proyecto.pdf`, con portada, índice, numeración de páginas y el estilo de las diapositivas.

Desde la raíz del repositorio:

```bash
uv run --no-project --with-requirements scripts/informe-pdf/requirements.txt \
    python scripts/informe-pdf/build_informe.py docs/informe-proyecto.md
```

- Necesita Microsoft Edge, Google Chrome o Chromium. Si no lo encuentra, indica la ruta con la variable `NIDS_PDF_BROWSER`.
- Los autores de la portada salen de la línea `Autores: A, B, C.` del informe.
- Opciones: `-o salida.pdf`, `--break-before 3` (secciones que empiezan en página nueva) y `--keep-html`.
- Para ver cómo se llena cada página: `python scripts/informe-pdf/layout_map.py docs/informe-proyecto.pdf`, con las mismas dependencias.

Las fuentes (Inter, Space Grotesk y Geist Mono) están en `fonts/`, con su licencia SIL Open Font License 1.1 (`OFL-*.txt`). La primera vez se generan sus versiones estáticas en `fonts/static/`, que no se suben a git.
