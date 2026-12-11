-- Hasta dónde se ha leído cada fichero del contrato.
CREATE TABLE ingest_offset (
    file         TEXT PRIMARY KEY,
    position     BIGINT NOT NULL DEFAULT 0 CHECK (position >= 0),
    -- Hora del dato más reciente leído (la que trae la línea, no la del reloj).
    last_data_ts TIMESTAMPTZ,
    last_read_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
