-- Consultas DNS (dns.jsonl). Se conservan 7 días. El contrato no les da
-- identificador: la clave hace que releer una línea no la duplique.
CREATE TABLE dns_query (
    ts        TIMESTAMPTZ NOT NULL,
    client_ip INET NOT NULL,
    qname     TEXT NOT NULL,
    qtype     TEXT NOT NULL,
    answers   INET[] NOT NULL,
    cached    BOOLEAN NOT NULL,
    result    TEXT NOT NULL,
    PRIMARY KEY (ts, client_ip, qname, qtype)
);

-- Un dispositivo por MAC, según las concesiones DHCP y el tráfico. No se borra nunca.
CREATE TABLE device (
    mac         MACADDR PRIMARY KEY,
    ip          INET NOT NULL,         -- la de la última vez que se vio
    hostname    TEXT,
    hostname_ts TIMESTAMPTZ,           -- de cuándo es `hostname`
    first_seen  TIMESTAMPTZ NOT NULL,
    last_seen   TIMESTAMPTZ NOT NULL,
    -- Desde que se vio por primera vez: no bajan al borrar los flujos viejos.
    up_bytes    BIGINT NOT NULL DEFAULT 0,
    down_bytes  BIGINT NOT NULL DEFAULT 0
);

-- De quién es cada IP: de `mac` desde `since` hasta la fila siguiente de esa IP.
CREATE TABLE device_ip (
    ip    INET NOT NULL,
    since TIMESTAMPTZ NOT NULL,
    mac   MACADDR NOT NULL,
    PRIMARY KEY (ip, since)
);

CREATE VIEW device_address AS
    SELECT mac, ip, since, lead(since) OVER (PARTITION BY ip ORDER BY since) AS until
    FROM device_ip;

-- Con la MAC, el tráfico de un equipo no se mezcla con el de otro que tuvo su IP.
-- Lo ya resumido no la tiene: se vacía y el tráfico se vuelve a leer del fichero.
TRUNCATE traffic_flow, traffic_summary;
DELETE FROM ingest_offset WHERE file = 'traffic.flows.jsonl';
ALTER TABLE traffic_summary
    ADD COLUMN src_mac MACADDR NOT NULL,
    ADD COLUMN dst_mac MACADDR NOT NULL,
    DROP CONSTRAINT traffic_summary_pkey,
    ADD PRIMARY KEY (step, ts, src_ip, dst_ip, src_mac, dst_mac);
