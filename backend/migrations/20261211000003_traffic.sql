-- Flujos de traffic.flows.jsonl y sus resúmenes por minuto y por hora.
--
-- Los resúmenes se actualizan al ingerir, en la misma transacción que los
-- flujos, y solo con los flujos que de verdad se insertan (los repetidos
-- de una relectura no suman dos veces). `step` es 'minute' u 'hour';
-- `bucket` es el principio del intervalo.

CREATE TABLE traffic_flow (
    flow_id         UUID PRIMARY KEY,
    first_ts        TIMESTAMPTZ NOT NULL,
    last_ts         TIMESTAMPTZ NOT NULL,
    src_ip          INET NOT NULL,
    src_port        INTEGER NOT NULL,
    src_mac         TEXT NOT NULL,
    dst_ip          INET NOT NULL,
    dst_port        INTEGER NOT NULL,
    dst_mac         TEXT NOT NULL,
    protocol        SMALLINT NOT NULL,
    src2dst_bytes   BIGINT NOT NULL,
    dst2src_bytes   BIGINT NOT NULL,
    src2dst_packets BIGINT NOT NULL,
    dst2src_packets BIGINT NOT NULL,
    in_scope        BOOLEAN NOT NULL,
    expiration      TEXT NOT NULL
);

CREATE INDEX traffic_flow_first_ts_idx ON traffic_flow (first_ts);
CREATE INDEX traffic_flow_src_idx ON traffic_flow (src_ip, first_ts);
CREATE INDEX traffic_flow_dst_idx ON traffic_flow (dst_ip, first_ts);

-- Tráfico total de la red (subida y bajada desde el punto de vista de la LAN).
CREATE TABLE traffic_total (
    step         TEXT NOT NULL CHECK (step IN ('minute', 'hour')),
    bucket       TIMESTAMPTZ NOT NULL,
    up_bytes     BIGINT NOT NULL DEFAULT 0,
    down_bytes   BIGINT NOT NULL DEFAULT 0,
    up_packets   BIGINT NOT NULL DEFAULT 0,
    down_packets BIGINT NOT NULL DEFAULT 0,
    flows        BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (step, bucket)
);

-- Cada host de la LAN (IP y MAC), con su propia subida y bajada.
CREATE TABLE traffic_host (
    step         TEXT NOT NULL CHECK (step IN ('minute', 'hour')),
    bucket       TIMESTAMPTZ NOT NULL,
    ip           INET NOT NULL,
    mac          TEXT NOT NULL,
    up_bytes     BIGINT NOT NULL DEFAULT 0,
    down_bytes   BIGINT NOT NULL DEFAULT 0,
    up_packets   BIGINT NOT NULL DEFAULT 0,
    down_packets BIGINT NOT NULL DEFAULT 0,
    flows        BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (step, bucket, ip, mac)
);

CREATE INDEX traffic_host_mac_idx ON traffic_host (mac, step, bucket);

-- Parejas cliente -> servidor.
CREATE TABLE traffic_conversation (
    step     TEXT NOT NULL CHECK (step IN ('minute', 'hour')),
    bucket   TIMESTAMPTZ NOT NULL,
    src_ip   INET NOT NULL,
    dst_ip   INET NOT NULL,
    bytes    BIGINT NOT NULL DEFAULT 0,
    packets  BIGINT NOT NULL DEFAULT 0,
    flows    BIGINT NOT NULL DEFAULT 0,
    first_ts TIMESTAMPTZ NOT NULL,
    last_ts  TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (step, bucket, src_ip, dst_ip)
);

-- IPs de fuera de la LAN.
CREATE TABLE traffic_destination (
    step    TEXT NOT NULL CHECK (step IN ('minute', 'hour')),
    bucket  TIMESTAMPTZ NOT NULL,
    ip      INET NOT NULL,
    bytes   BIGINT NOT NULL DEFAULT 0,
    packets BIGINT NOT NULL DEFAULT 0,
    flows   BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (step, bucket, ip)
);
