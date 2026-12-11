-- Consultas DNS, concesiones DHCP, inventario de dispositivos y caché de
-- país y ASN.

-- dns.jsonl no trae id: la clave única hace que releer el fichero (por
-- ejemplo tras sustituirlo) no duplique filas.
CREATE TABLE dns_query (
    id        BIGSERIAL PRIMARY KEY,
    ts        TIMESTAMPTZ NOT NULL,
    client_ip INET NOT NULL,
    qname     TEXT NOT NULL,
    qtype     TEXT NOT NULL,
    answers   INET[] NOT NULL,
    cached    BOOLEAN NOT NULL,
    result    TEXT NOT NULL,
    UNIQUE (ts, client_ip, qname, qtype)
);

CREATE INDEX dns_query_ts_idx ON dns_query (ts);
CREATE INDEX dns_query_client_idx ON dns_query (client_ip, ts);

-- Cada cambio de leases.jsonl, tal cual (también con clave única).
CREATE TABLE lease_event (
    id       BIGSERIAL PRIMARY KEY,
    ts       TIMESTAMPTZ NOT NULL,
    event    TEXT NOT NULL,
    mac      TEXT NOT NULL,
    ip       INET NOT NULL,
    hostname TEXT,
    expires  TIMESTAMPTZ,
    UNIQUE (ts, event, mac, ip)
);

CREATE INDEX lease_event_mac_idx ON lease_event (mac, ts);

-- Inventario: un dispositivo por MAC. Se completa con las concesiones y
-- con el tráfico. Nunca se borra.
CREATE TABLE device (
    mac         TEXT PRIMARY KEY,
    ip          INET,
    hostname    TEXT,
    first_seen  TIMESTAMPTZ NOT NULL,
    last_seen   TIMESTAMPTZ NOT NULL,
    total_bytes BIGINT NOT NULL DEFAULT 0,
    leased      BOOLEAN NOT NULL DEFAULT false,
    -- Hora del último cambio de concesión aplicado (para no aplicar uno
    -- antiguo encima de uno nuevo si el fichero se relee).
    lease_ts    TIMESTAMPTZ
);

CREATE INDEX device_ip_idx ON device (ip);
CREATE INDEX device_last_seen_idx ON device (last_seen);

-- País y ASN de las IPs externas. Lo rellena la tarea de enriquecimiento;
-- NULL = desconocido (la IP no está en la base).
CREATE TABLE ip_info (
    ip         INET PRIMARY KEY,
    country    TEXT,
    asn        BIGINT,
    as_org     TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Índices para las consultas por rango de los resúmenes.
CREATE INDEX traffic_destination_range_idx ON traffic_destination (step, bucket);
CREATE INDEX traffic_host_range_idx ON traffic_host (step, bucket);
CREATE INDEX traffic_conversation_src_idx ON traffic_conversation (src_ip, step, bucket);
CREATE INDEX traffic_conversation_dst_idx ON traffic_conversation (dst_ip, step, bucket);
