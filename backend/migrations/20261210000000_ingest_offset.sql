-- Progreso de la ingesta de cada fichero del contrato (docs/fase2/contrato.md).
--
-- La ingesta (tarea 2) guarda aquí, en la misma transacción que las filas que
-- inserta, hasta qué byte ha leído cada fichero. `fingerprint` es una huella de
-- la primera línea: si cambia, el fichero se ha sustituido y se vuelve a leer
-- desde el principio. Se usa en lugar del inodo, que no existe igual en Windows.
CREATE TABLE ingest_offset (
    file_name    TEXT PRIMARY KEY,
    byte_offset  BIGINT NOT NULL DEFAULT 0 CHECK (byte_offset >= 0),
    fingerprint  TEXT,
    -- Cuándo se ingirió la última línea; lo usa GET /health.
    last_line_at TIMESTAMPTZ,
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
