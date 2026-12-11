//! Tráfico: inserción de `traffic.flows.jsonl` con sus resúmenes, y las
//! consultas de `TrafficReader`.

use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_application::PortError;
use nids_application::ports::CommitOutcome;
use nids_application::traffic::TrafficReader;
use nids_domain::query::{Page, PageRequest, TimeRange};
use nids_domain::traffic::{
    ConversationTraffic, HostTraffic, LanSubnet, Step, TotalRow, TrafficFlow, Volume, summarize,
};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::PgStore;
use crate::alerts::{parse_ip, sql_int};

/// `i64` de PostgreSQL (BIGINT) a `u64`. Los valores nunca son negativos.
fn to_u64(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

/// Inserta los flujos y suma a los resúmenes **solo** los que eran nuevos
/// (`RETURNING flow_id`): una relectura del fichero no cuenta dos veces.
pub(crate) async fn insert_traffic_flows(
    tx: &mut Transaction<'_, Postgres>,
    flows: &[TrafficFlow],
    lan: &LanSubnet,
) -> Result<CommitOutcome, PortError> {
    if flows.is_empty() {
        return Ok(CommitOutcome::default());
    }
    let ips = |f: fn(&TrafficFlow) -> String| flows.iter().map(f).collect::<Vec<_>>();
    let ints = |f: fn(&TrafficFlow) -> i64| flows.iter().map(f).collect::<Vec<_>>();
    let new_ids: Vec<Uuid> = sqlx::query_scalar(
        "INSERT INTO traffic_flow (flow_id, first_ts, last_ts, src_ip, src_port, src_mac,
                                   dst_ip, dst_port, dst_mac, protocol, src2dst_bytes,
                                   dst2src_bytes, src2dst_packets, dst2src_packets,
                                   in_scope, expiration)
         SELECT * FROM UNNEST($1::uuid[], $2::timestamptz[], $3::timestamptz[],
                              $4::text[]::inet[], $5::int[], $6::text[], $7::text[]::inet[],
                              $8::int[], $9::text[], $10::smallint[], $11::bigint[],
                              $12::bigint[], $13::bigint[], $14::bigint[], $15::bool[],
                              $16::text[])
         ON CONFLICT (flow_id) DO NOTHING
         RETURNING flow_id",
    )
    .bind(flows.iter().map(|f| f.flow_id).collect::<Vec<_>>())
    .bind(flows.iter().map(|f| f.first_ts).collect::<Vec<_>>())
    .bind(flows.iter().map(|f| f.last_ts).collect::<Vec<_>>())
    .bind(ips(|f| f.src_ip.to_string()))
    .bind(
        flows
            .iter()
            .map(|f| i32::from(f.src_port))
            .collect::<Vec<_>>(),
    )
    .bind(ips(|f| f.src_mac.clone()))
    .bind(ips(|f| f.dst_ip.to_string()))
    .bind(
        flows
            .iter()
            .map(|f| i32::from(f.dst_port))
            .collect::<Vec<_>>(),
    )
    .bind(ips(|f| f.dst_mac.clone()))
    .bind(
        flows
            .iter()
            .map(|f| i16::from(f.protocol))
            .collect::<Vec<_>>(),
    )
    .bind(ints(|f| sql_int(f.src2dst_bytes)))
    .bind(ints(|f| sql_int(f.dst2src_bytes)))
    .bind(ints(|f| sql_int(f.src2dst_packets)))
    .bind(ints(|f| sql_int(f.dst2src_packets)))
    .bind(flows.iter().map(|f| f.in_scope).collect::<Vec<_>>())
    .bind(
        flows
            .iter()
            .map(|f| f.expiration.as_str())
            .collect::<Vec<_>>(),
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(PortError::new)?;

    let new: HashSet<Uuid> = new_ids.into_iter().collect();
    let fresh: Vec<TrafficFlow> = flows
        .iter()
        .filter(|f| new.contains(&f.flow_id))
        .cloned()
        .collect();
    for step in Step::ALL {
        add_summary(tx, *step, &fresh, lan).await?;
    }
    crate::network::add_device_activity(tx, &fresh, lan).await?;
    Ok(CommitOutcome {
        inserted: u64::try_from(new.len()).unwrap_or(0),
        new_alerts: Vec::new(),
    })
}

/// Suma a las tablas de resumen lo que aportan unos flujos nuevos.
/// `ON CONFLICT ... DO UPDATE` suma a la fila existente si ya había una.
async fn add_summary(
    tx: &mut Transaction<'_, Postgres>,
    step: Step,
    flows: &[TrafficFlow],
    lan: &LanSubnet,
) -> Result<(), PortError> {
    if flows.is_empty() {
        return Ok(());
    }
    let s = summarize(flows, lan, step);
    let step_name = step.as_str();

    // Total.
    let (buckets, rows): (Vec<_>, Vec<_>) = s.total.iter().map(|(b, r)| (*b, *r)).unzip();
    sqlx::query(
        "INSERT INTO traffic_total (step, bucket, up_bytes, down_bytes, up_packets,
                                    down_packets, flows)
         SELECT $1, * FROM UNNEST($2::timestamptz[], $3::bigint[], $4::bigint[],
                                  $5::bigint[], $6::bigint[], $7::bigint[])
         ON CONFLICT (step, bucket) DO UPDATE SET
             up_bytes     = traffic_total.up_bytes + EXCLUDED.up_bytes,
             down_bytes   = traffic_total.down_bytes + EXCLUDED.down_bytes,
             up_packets   = traffic_total.up_packets + EXCLUDED.up_packets,
             down_packets = traffic_total.down_packets + EXCLUDED.down_packets,
             flows        = traffic_total.flows + EXCLUDED.flows",
    )
    .bind(step_name)
    .bind(buckets)
    .bind(
        rows.iter()
            .map(|r| sql_int(r.volume.up_bytes))
            .collect::<Vec<_>>(),
    )
    .bind(
        rows.iter()
            .map(|r| sql_int(r.volume.down_bytes))
            .collect::<Vec<_>>(),
    )
    .bind(
        rows.iter()
            .map(|r| sql_int(r.volume.up_packets))
            .collect::<Vec<_>>(),
    )
    .bind(
        rows.iter()
            .map(|r| sql_int(r.volume.down_packets))
            .collect::<Vec<_>>(),
    )
    .bind(rows.iter().map(|r| sql_int(r.flows)).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await
    .map_err(PortError::new)?;

    // Hosts de la LAN.
    if !s.hosts.is_empty() {
        let keys: Vec<_> = s.hosts.keys().cloned().collect();
        let rows: Vec<_> = s.hosts.values().copied().collect();
        sqlx::query(
            "INSERT INTO traffic_host (step, bucket, ip, mac, up_bytes, down_bytes, up_packets,
                                       down_packets, flows)
             SELECT $1, * FROM UNNEST($2::timestamptz[], $3::text[]::inet[], $4::text[],
                                      $5::bigint[], $6::bigint[], $7::bigint[], $8::bigint[],
                                      $9::bigint[])
             ON CONFLICT (step, bucket, ip, mac) DO UPDATE SET
                 up_bytes     = traffic_host.up_bytes + EXCLUDED.up_bytes,
                 down_bytes   = traffic_host.down_bytes + EXCLUDED.down_bytes,
                 up_packets   = traffic_host.up_packets + EXCLUDED.up_packets,
                 down_packets = traffic_host.down_packets + EXCLUDED.down_packets,
                 flows        = traffic_host.flows + EXCLUDED.flows",
        )
        .bind(step_name)
        .bind(keys.iter().map(|k| k.0).collect::<Vec<_>>())
        .bind(keys.iter().map(|k| k.1.to_string()).collect::<Vec<_>>())
        .bind(keys.iter().map(|k| k.2.clone()).collect::<Vec<_>>())
        .bind(
            rows.iter()
                .map(|r| sql_int(r.volume.up_bytes))
                .collect::<Vec<_>>(),
        )
        .bind(
            rows.iter()
                .map(|r| sql_int(r.volume.down_bytes))
                .collect::<Vec<_>>(),
        )
        .bind(
            rows.iter()
                .map(|r| sql_int(r.volume.up_packets))
                .collect::<Vec<_>>(),
        )
        .bind(
            rows.iter()
                .map(|r| sql_int(r.volume.down_packets))
                .collect::<Vec<_>>(),
        )
        .bind(rows.iter().map(|r| sql_int(r.flows)).collect::<Vec<_>>())
        .execute(&mut **tx)
        .await
        .map_err(PortError::new)?;
    }

    // Conversaciones.
    let keys: Vec<_> = s.conversations.keys().copied().collect();
    let rows: Vec<_> = s.conversations.values().copied().collect();
    sqlx::query(
        "INSERT INTO traffic_conversation (step, bucket, src_ip, dst_ip, bytes, packets, flows,
                                           first_ts, last_ts)
         SELECT $1, * FROM UNNEST($2::timestamptz[], $3::text[]::inet[], $4::text[]::inet[],
                                  $5::bigint[], $6::bigint[], $7::bigint[],
                                  $8::timestamptz[], $9::timestamptz[])
         ON CONFLICT (step, bucket, src_ip, dst_ip) DO UPDATE SET
             bytes    = traffic_conversation.bytes + EXCLUDED.bytes,
             packets  = traffic_conversation.packets + EXCLUDED.packets,
             flows    = traffic_conversation.flows + EXCLUDED.flows,
             first_ts = LEAST(traffic_conversation.first_ts, EXCLUDED.first_ts),
             last_ts  = GREATEST(traffic_conversation.last_ts, EXCLUDED.last_ts)",
    )
    .bind(step_name)
    .bind(keys.iter().map(|k| k.0).collect::<Vec<_>>())
    .bind(keys.iter().map(|k| k.1.to_string()).collect::<Vec<_>>())
    .bind(keys.iter().map(|k| k.2.to_string()).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| sql_int(r.bytes)).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| sql_int(r.packets)).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| sql_int(r.flows)).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.first_ts).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.last_ts).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await
    .map_err(PortError::new)?;

    // Destinos externos.
    if !s.destinations.is_empty() {
        let keys: Vec<_> = s.destinations.keys().copied().collect();
        let rows: Vec<_> = s.destinations.values().copied().collect();
        sqlx::query(
            "INSERT INTO traffic_destination (step, bucket, ip, bytes, packets, flows)
             SELECT $1, * FROM UNNEST($2::timestamptz[], $3::text[]::inet[], $4::bigint[],
                                      $5::bigint[], $6::bigint[])
             ON CONFLICT (step, bucket, ip) DO UPDATE SET
                 bytes   = traffic_destination.bytes + EXCLUDED.bytes,
                 packets = traffic_destination.packets + EXCLUDED.packets,
                 flows   = traffic_destination.flows + EXCLUDED.flows",
        )
        .bind(step_name)
        .bind(keys.iter().map(|k| k.0).collect::<Vec<_>>())
        .bind(keys.iter().map(|k| k.1.to_string()).collect::<Vec<_>>())
        .bind(rows.iter().map(|r| sql_int(r.bytes)).collect::<Vec<_>>())
        .bind(rows.iter().map(|r| sql_int(r.packets)).collect::<Vec<_>>())
        .bind(rows.iter().map(|r| sql_int(r.flows)).collect::<Vec<_>>())
        .execute(&mut **tx)
        .await
        .map_err(PortError::new)?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct HostRowSql {
    ip: String,
    mac: String,
    up_bytes: i64,
    down_bytes: i64,
    up_packets: i64,
    down_packets: i64,
    flows: i64,
}

#[derive(sqlx::FromRow)]
struct ConversationRowSql {
    src_ip: String,
    dst_ip: String,
    bytes: i64,
    packets: i64,
    flows: i64,
    first_ts: DateTime<Utc>,
    last_ts: DateTime<Utc>,
}

#[async_trait]
impl TrafficReader for PgStore {
    async fn totals(
        &self,
        step: Step,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<BTreeMap<DateTime<Utc>, TotalRow>, PortError> {
        let rows: Vec<(DateTime<Utc>, i64, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT bucket, up_bytes, down_bytes, up_packets, down_packets, flows
             FROM traffic_total WHERE step = $1 AND bucket >= $2 AND bucket < $3",
        )
        .bind(step.as_str())
        .bind(from)
        .bind(to)
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        Ok(rows
            .into_iter()
            .map(|(bucket, ub, db, up, dp, flows)| {
                let row = TotalRow {
                    volume: Volume {
                        up_bytes: to_u64(ub),
                        down_bytes: to_u64(db),
                        up_packets: to_u64(up),
                        down_packets: to_u64(dp),
                    },
                    flows: to_u64(flows),
                };
                (bucket, row)
            })
            .collect())
    }

    async fn top_hosts(
        &self,
        step: Step,
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<HostTraffic>, PortError> {
        let from = step.floor(range.from);
        let total =
            count_groups(self, "traffic_host", "ip, mac", step, from, range.to, &[]).await?;
        let rows: Vec<HostRowSql> = sqlx::query_as(
            "SELECT host(ip) AS ip, mac,
                    sum(up_bytes)::bigint AS up_bytes, sum(down_bytes)::bigint AS down_bytes,
                    sum(up_packets)::bigint AS up_packets,
                    sum(down_packets)::bigint AS down_packets,
                    sum(flows)::bigint AS flows
             FROM traffic_host
             WHERE step = $1 AND bucket >= $2 AND bucket < $3
             GROUP BY ip, mac
             ORDER BY sum(up_bytes + down_bytes) DESC, ip, mac
             LIMIT $4 OFFSET $5",
        )
        .bind(step.as_str())
        .bind(from)
        .bind(range.to)
        .bind(sql_int(page.limit()))
        .bind(sql_int(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        let items = rows
            .into_iter()
            .map(|r| {
                Ok(HostTraffic {
                    ip: parse_ip(&r.ip)?,
                    mac: r.mac,
                    volume: Volume {
                        up_bytes: to_u64(r.up_bytes),
                        down_bytes: to_u64(r.down_bytes),
                        up_packets: to_u64(r.up_packets),
                        down_packets: to_u64(r.down_packets),
                    },
                    flows: to_u64(r.flows),
                })
            })
            .collect::<Result<Vec<_>, PortError>>()?;
        Ok(page_of(items, page, total))
    }

    async fn top_conversations(
        &self,
        step: Step,
        range: &TimeRange,
        ips: &[IpAddr],
        page: PageRequest,
    ) -> Result<Page<ConversationTraffic>, PortError> {
        let from = step.floor(range.from);
        let ip_texts: Vec<String> = ips.iter().map(ToString::to_string).collect();
        let total = count_groups(
            self,
            "traffic_conversation",
            "src_ip, dst_ip",
            step,
            from,
            range.to,
            &ip_texts,
        )
        .await?;
        let rows: Vec<ConversationRowSql> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT host(src_ip) AS src_ip, host(dst_ip) AS dst_ip,
                    sum(bytes)::bigint AS bytes, sum(packets)::bigint AS packets,
                    sum(flows)::bigint AS flows, min(first_ts) AS first_ts,
                    max(last_ts) AS last_ts
             FROM traffic_conversation
             WHERE step = $1 AND bucket >= $2 AND bucket < $3 AND {CONVERSATION_IPS}
             GROUP BY src_ip, dst_ip
             ORDER BY sum(bytes) DESC, src_ip, dst_ip
             LIMIT $5 OFFSET $6"
        )))
        .bind(step.as_str())
        .bind(from)
        .bind(range.to)
        .bind(&ip_texts)
        .bind(sql_int(page.limit()))
        .bind(sql_int(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        let items = rows
            .into_iter()
            .map(|r| {
                Ok(ConversationTraffic {
                    src_ip: parse_ip(&r.src_ip)?,
                    dst_ip: parse_ip(&r.dst_ip)?,
                    bytes: to_u64(r.bytes),
                    packets: to_u64(r.packets),
                    flows: to_u64(r.flows),
                    first_ts: r.first_ts,
                    last_ts: r.last_ts,
                })
            })
            .collect::<Result<Vec<_>, PortError>>()?;
        Ok(page_of(items, page, total))
    }
}

/// Filtro opcional de conversaciones por IP (lista vacía = todas).
const CONVERSATION_IPS: &str = "(cardinality($4::text[]) = 0
      OR src_ip = ANY($4::text[]::inet[]) OR dst_ip = ANY($4::text[]::inet[]))";

/// Número de grupos distintos de `table` en el rango (para `total`).
/// `table` y `keys` son constantes del código, nunca vienen del usuario.
async fn count_groups(
    store: &PgStore,
    table: &'static str,
    keys: &'static str,
    step: Step,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    ips: &[String],
) -> Result<u64, PortError> {
    // `$4` solo filtra en las conversaciones; en los hosts se ignora.
    let filter = if table == "traffic_conversation" {
        CONVERSATION_IPS
    } else {
        "$4::text[] IS NOT NULL"
    };
    let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM (SELECT 1 FROM {table}
                               WHERE step = $1 AND bucket >= $2 AND bucket < $3
                                 AND {filter}
                               GROUP BY {keys}) AS g"
    )))
    .bind(step.as_str())
    .bind(from)
    .bind(to)
    .bind(ips)
    .fetch_one(&store.pool)
    .await
    .map_err(PortError::new)?;
    Ok(to_u64(n))
}

fn page_of<T>(items: Vec<T>, page: PageRequest, total: u64) -> Page<T> {
    Page {
        items,
        page: page.page,
        page_size: page.page_size,
        total,
    }
}
