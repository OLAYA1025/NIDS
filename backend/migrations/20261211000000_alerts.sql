-- Alertas agregadas (alerts.jsonl) y flujos marcados (alerts.flows.jsonl).
-- Los datos del modelo no se modifican nunca; el panel solo cambia `status`.

CREATE TABLE alert (
    alert_id    UUID PRIMARY KEY,
    ts          TIMESTAMPTZ NOT NULL,
    label       TEXT NOT NULL CHECK (label IN ('PortScan', 'DoS', 'DDoS', 'FuerzaBruta')),
    role        TEXT NOT NULL CHECK (role IN ('origen', 'destino')),
    ip          INET NOT NULL,
    target      INET,
    flows       INTEGER NOT NULL CHECK (flows >= 1),
    confidence  DOUBLE PRECISION NOT NULL CHECK (confidence BETWEEN 0 AND 1),
    first_ts    TIMESTAMPTZ NOT NULL,
    last_ts     TIMESTAMPTZ NOT NULL,
    dst_ports   INTEGER[] NOT NULL,
    peers       INTEGER NOT NULL CHECK (peers >= 1),
    flow_ids    UUID[] NOT NULL,
    status      TEXT NOT NULL DEFAULT 'nueva'
                CHECK (status IN ('nueva', 'revisada', 'falsa_alarma')),
    ingested_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX alert_ts_idx ON alert (ts DESC);
CREATE INDEX alert_status_idx ON alert (status);
CREATE INDEX alert_ip_idx ON alert (ip);
CREATE INDEX alert_target_idx ON alert (target) WHERE target IS NOT NULL;

-- Sin clave foránea hacia `alert` ni hacia el tráfico: un flujo marcado puede
-- llegar antes que su alerta (se leen ficheros distintos a la vez) y su línea
-- de tráfico puede no llegar nunca (ver contrato.md).
CREATE TABLE flow_alert (
    flow_id    UUID PRIMARY KEY,
    alert_id   UUID,
    ts         TIMESTAMPTZ NOT NULL,
    src_ip     INET NOT NULL,
    src_port   INTEGER NOT NULL CHECK (src_port BETWEEN 0 AND 65535),
    dst_ip     INET NOT NULL,
    dst_port   INTEGER NOT NULL CHECK (dst_port BETWEEN 0 AND 65535),
    protocol   SMALLINT NOT NULL CHECK (protocol BETWEEN 0 AND 255),
    label      TEXT NOT NULL CHECK (label IN ('PortScan', 'DoS', 'DDoS', 'FuerzaBruta')),
    confidence DOUBLE PRECISION NOT NULL CHECK (confidence BETWEEN 0 AND 1)
);

CREATE INDEX flow_alert_alert_idx ON flow_alert (alert_id) WHERE alert_id IS NOT NULL;
CREATE INDEX flow_alert_ts_idx ON flow_alert (ts);
