-- Alertas agregadas (alerts.jsonl). Los datos del modelo no se modifican nunca:
-- el panel solo cambia `status`.
CREATE TABLE alert (
    alert_id   UUID PRIMARY KEY,
    ts         TIMESTAMPTZ NOT NULL,
    label      TEXT NOT NULL,
    role       TEXT NOT NULL CHECK (role IN ('origen', 'destino')),
    ip         INET NOT NULL,
    target     INET,
    flows      BIGINT NOT NULL,
    confidence DOUBLE PRECISION NOT NULL,
    first_ts   TIMESTAMPTZ NOT NULL,
    last_ts    TIMESTAMPTZ NOT NULL,
    dst_ports  INTEGER[] NOT NULL,
    peers      BIGINT NOT NULL,
    flow_ids   UUID[] NOT NULL,
    status     TEXT NOT NULL DEFAULT 'nueva'
               CHECK (status IN ('nueva', 'revisada', 'falsa_alarma'))
);
CREATE INDEX alert_ts_idx ON alert (ts DESC);

-- Flujos marcados como ataque (alerts.flows.jsonl).
-- Sin claves foráneas a propósito: no hay orden garantizado entre ficheros, y un
-- flujo puede llegar antes que su alerta o que su línea de tráfico.
CREATE TABLE flow_alert (
    flow_id    UUID PRIMARY KEY,
    ts         TIMESTAMPTZ NOT NULL,
    src_ip     INET NOT NULL,
    src_port   INTEGER NOT NULL,
    dst_ip     INET NOT NULL,
    dst_port   INTEGER NOT NULL,
    protocol   SMALLINT NOT NULL,
    label      TEXT NOT NULL,
    confidence DOUBLE PRECISION NOT NULL,
    alert_id   UUID
);
CREATE INDEX flow_alert_alert_id_idx ON flow_alert (alert_id);

-- Para saber si el fichero de ahora es el mismo que se estaba leyendo.
ALTER TABLE ingest_offset
    ADD COLUMN file_id TEXT,  -- inodo (en Windows, su equivalente)
    ADD COLUMN head    BYTEA; -- primeros bytes ya leídos
