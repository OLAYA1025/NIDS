-- Cada flujo de la red (traffic.flows.jsonl). Se conserva 7 días.
CREATE TABLE traffic_flow (
    flow_id         UUID PRIMARY KEY,
    first_ts        TIMESTAMPTZ NOT NULL,
    last_ts         TIMESTAMPTZ NOT NULL,
    src_ip          INET NOT NULL,
    src_port        INTEGER NOT NULL,
    src_mac         MACADDR NOT NULL,
    dst_ip          INET NOT NULL,
    dst_port        INTEGER NOT NULL,
    dst_mac         MACADDR NOT NULL,
    protocol        SMALLINT NOT NULL,
    ip_version      SMALLINT NOT NULL,
    src2dst_bytes   BIGINT NOT NULL,
    dst2src_bytes   BIGINT NOT NULL,
    src2dst_packets BIGINT NOT NULL,
    dst2src_packets BIGINT NOT NULL,
    in_scope        BOOLEAN NOT NULL,
    expiration      TEXT NOT NULL
);
CREATE INDEX traffic_flow_last_ts_idx ON traffic_flow (last_ts);

-- Resumen por minuto y por hora de cada conversación (cliente y servidor), sin
-- multicast ni broadcast. El total, los hosts y los destinos se suman desde aquí.
CREATE TABLE traffic_summary (
    step            TEXT NOT NULL CHECK (step IN ('minute', 'hour')),
    ts              TIMESTAMPTZ NOT NULL, -- comienzo del intervalo
    src_ip          INET NOT NULL,
    dst_ip          INET NOT NULL,
    src2dst_bytes   BIGINT NOT NULL,
    dst2src_bytes   BIGINT NOT NULL,
    src2dst_packets BIGINT NOT NULL,
    dst2src_packets BIGINT NOT NULL,
    flows           BIGINT NOT NULL, -- los que empiezan en el intervalo
    duration_ms     BIGINT NOT NULL, -- suma del tiempo de sus flujos dentro del intervalo
    PRIMARY KEY (step, ts, src_ip, dst_ip)
);
