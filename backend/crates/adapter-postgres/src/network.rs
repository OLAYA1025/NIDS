//! DNS, concesiones, inventario, destinos, resumen, exportación, caché de
//! país y ASN, y retención.

use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_application::PortError;
use nids_application::network::{
    DestinationReader, DeviceReader, ExportItem, ExportReader, IpInfoStore, OverviewReader,
    RetentionStore,
};
use nids_application::ports::CommitOutcome;
use nids_domain::alert::{AlertEvent, AlertRecord};
use nids_domain::contract::{AttackLabel, FlowAlert};
use nids_domain::network::{
    AsnStat, CountryStat, Device, DnsQuery, DomainStat, IpInfo, Lease, LeaseEvent, Overview,
    PurgeReport, device_activity, retention,
};
use nids_domain::query::{Page, PageRequest, TimeRange};
use nids_domain::traffic::{LanSubnet, Step, TotalRow, TrafficFlow, Volume};
use sqlx::{Postgres, Transaction};

use crate::PgStore;
use crate::alert_events::{EVENT_COLUMNS, EventRow};
use crate::alerts::{ALERT_COLUMNS, AlertRow, FLOW_ALERT_COLUMNS, FlowAlertRow, parse_ip, sql_int};

fn to_u64(n: i64) -> u64 {
    u64::try_from(n).unwrap_or(0)
}

fn texts(ips: &[IpAddr]) -> Vec<String> {
    ips.iter().map(ToString::to_string).collect()
}

fn page_of<T>(items: Vec<T>, page: PageRequest, total: i64) -> Page<T> {
    Page {
        items,
        page: page.page,
        page_size: page.page_size,
        total: to_u64(total),
    }
}

// ----------------------------------------------------------------- ingesta

/// `dns.jsonl`: la clave única (hora, cliente, nombre, tipo) evita
/// duplicados si el fichero se relee.
pub(crate) async fn insert_dns(
    tx: &mut Transaction<'_, Postgres>,
    queries: &[DnsQuery],
) -> Result<CommitOutcome, PortError> {
    if queries.is_empty() {
        return Ok(CommitOutcome::default());
    }
    // Un array de arrays de PostgreSQL tiene que ser "rectangular"; las
    // respuestas tienen longitudes distintas, así que van como texto
    // `{a,b}` y se convierten dentro de la consulta.
    let answers: Vec<String> = queries
        .iter()
        .map(|q| format!("{{{}}}", texts(&q.answers).join(",")))
        .collect();
    let result = sqlx::query(
        "INSERT INTO dns_query (ts, client_ip, qname, qtype, answers, cached, result)
         SELECT ts, client_ip::inet, qname, qtype, answers::inet[], cached, result
         FROM UNNEST($1::timestamptz[], $2::text[], $3::text[], $4::text[], $5::text[],
                     $6::bool[], $7::text[])
              AS t(ts, client_ip, qname, qtype, answers, cached, result)
         ON CONFLICT (ts, client_ip, qname, qtype) DO NOTHING",
    )
    .bind(queries.iter().map(|q| q.ts).collect::<Vec<_>>())
    .bind(
        queries
            .iter()
            .map(|q| q.client_ip.to_string())
            .collect::<Vec<_>>(),
    )
    .bind(queries.iter().map(|q| q.qname.clone()).collect::<Vec<_>>())
    .bind(queries.iter().map(|q| q.qtype.clone()).collect::<Vec<_>>())
    .bind(answers)
    .bind(queries.iter().map(|q| q.cached).collect::<Vec<_>>())
    .bind(
        queries
            .iter()
            .map(|q| q.result.as_str())
            .collect::<Vec<_>>(),
    )
    .execute(&mut **tx)
    .await
    .map_err(PortError::new)?;
    Ok(CommitOutcome {
        inserted: result.rows_affected(),
        new_alerts: Vec::new(),
    })
}

/// `leases.jsonl`: guarda cada cambio y lo aplica al inventario. Solo se
/// aplican los cambios nuevos, y nunca uno más antiguo que el último
/// aplicado a esa MAC.
pub(crate) async fn insert_leases(
    tx: &mut Transaction<'_, Postgres>,
    leases: &[Lease],
) -> Result<CommitOutcome, PortError> {
    let mut inserted = 0;
    for l in leases {
        let new: Option<i64> = sqlx::query_scalar(
            "INSERT INTO lease_event (ts, event, mac, ip, hostname, expires)
             VALUES ($1, $2, $3, $4::inet, $5, $6)
             ON CONFLICT (ts, event, mac, ip) DO NOTHING
             RETURNING id",
        )
        .bind(l.ts)
        .bind(l.event.as_str())
        .bind(&l.mac)
        .bind(l.ip.to_string())
        .bind(&l.hostname)
        .bind(l.expires)
        .fetch_optional(&mut **tx)
        .await
        .map_err(PortError::new)?;
        if new.is_none() {
            continue;
        }
        inserted += 1;
        // Un cambio se aplica si es igual o más reciente que el último
        // aplicado. En `UPDATE SET` las columnas de `device` aún tienen el
        // valor antiguo, así que todas las expresiones comparan lo mismo.
        sqlx::query(
            "INSERT INTO device (mac, ip, hostname, first_seen, last_seen, leased, lease_ts)
             VALUES ($1, $2::inet, $3, $4, $4, $5, $4)
             ON CONFLICT (mac) DO UPDATE SET
                 ip = CASE WHEN device.lease_ts IS NULL OR EXCLUDED.lease_ts >= device.lease_ts
                           THEN EXCLUDED.ip ELSE device.ip END,
                 hostname = CASE WHEN device.lease_ts IS NULL OR EXCLUDED.lease_ts >= device.lease_ts
                                 THEN COALESCE(EXCLUDED.hostname, device.hostname)
                                 ELSE device.hostname END,
                 leased = CASE WHEN device.lease_ts IS NULL OR EXCLUDED.lease_ts >= device.lease_ts
                               THEN EXCLUDED.leased ELSE device.leased END,
                 lease_ts = GREATEST(device.lease_ts, EXCLUDED.lease_ts),
                 first_seen = LEAST(device.first_seen, EXCLUDED.first_seen),
                 last_seen = GREATEST(device.last_seen, EXCLUDED.last_seen)",
        )
        .bind(&l.mac)
        .bind(l.ip.to_string())
        .bind(&l.hostname)
        .bind(l.ts)
        .bind(l.event != LeaseEvent::Baja)
        .execute(&mut **tx)
        .await
        .map_err(PortError::new)?;
    }
    Ok(CommitOutcome {
        inserted,
        new_alerts: Vec::new(),
    })
}

/// Suma al inventario la actividad de unos flujos **nuevos**.
pub(crate) async fn add_device_activity(
    tx: &mut Transaction<'_, Postgres>,
    flows: &[TrafficFlow],
    lan: &LanSubnet,
) -> Result<(), PortError> {
    let activity = device_activity(flows, lan);
    if activity.is_empty() {
        return Ok(());
    }
    let macs: Vec<String> = activity.keys().cloned().collect();
    let rows: Vec<_> = activity.values().cloned().collect();
    sqlx::query(
        "INSERT INTO device (mac, ip, first_seen, last_seen, total_bytes)
         SELECT mac, ip::inet, first_seen, last_seen, bytes
         FROM UNNEST($1::text[], $2::text[], $3::timestamptz[], $4::timestamptz[],
                     $5::bigint[]) AS t(mac, ip, first_seen, last_seen, bytes)
         ON CONFLICT (mac) DO UPDATE SET
             ip = CASE WHEN EXCLUDED.last_seen >= device.last_seen
                       THEN EXCLUDED.ip ELSE device.ip END,
             first_seen  = LEAST(device.first_seen, EXCLUDED.first_seen),
             last_seen   = GREATEST(device.last_seen, EXCLUDED.last_seen),
             total_bytes = device.total_bytes + EXCLUDED.total_bytes",
    )
    .bind(macs)
    .bind(rows.iter().map(|r| r.ip.to_string()).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.first_seen).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| r.last_seen).collect::<Vec<_>>())
    .bind(rows.iter().map(|r| sql_int(r.bytes)).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await
    .map_err(PortError::new)?;
    Ok(())
}

// -------------------------------------------------------- caché ip_info

#[async_trait]
impl IpInfoStore for PgStore {
    async fn missing_ip_info(&self, limit: u32) -> Result<Vec<IpAddr>, PortError> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT host(d.ip) FROM traffic_destination d
             WHERE d.step = 'hour' AND NOT EXISTS (SELECT 1 FROM ip_info i WHERE i.ip = d.ip)
             LIMIT $1",
        )
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        rows.iter().map(|ip| parse_ip(ip)).collect()
    }

    async fn save_ip_info(&self, items: &[(IpAddr, IpInfo)]) -> Result<(), PortError> {
        if items.is_empty() {
            return Ok(());
        }
        sqlx::query(
            "INSERT INTO ip_info (ip, country, asn, as_org)
             SELECT ip::inet, country, asn, as_org
             FROM UNNEST($1::text[], $2::text[], $3::bigint[], $4::text[])
                  AS t(ip, country, asn, as_org)
             ON CONFLICT (ip) DO UPDATE SET
                 country = EXCLUDED.country, asn = EXCLUDED.asn,
                 as_org = EXCLUDED.as_org, updated_at = now()",
        )
        .bind(items.iter().map(|i| i.0.to_string()).collect::<Vec<_>>())
        .bind(
            items
                .iter()
                .map(|i| i.1.country.clone())
                .collect::<Vec<_>>(),
        )
        .bind(
            items
                .iter()
                .map(|i| i.1.asn.map(i64::from))
                .collect::<Vec<_>>(),
        )
        .bind(items.iter().map(|i| i.1.as_org.clone()).collect::<Vec<_>>())
        .execute(&self.pool)
        .await
        .map_err(PortError::new)?;
        Ok(())
    }
}

// --------------------------------------------------------------- destinos

const DEST_FROM: &str = "traffic_destination d LEFT JOIN ip_info i ON i.ip = d.ip
     WHERE d.step = $1 AND d.bucket >= $2 AND d.bucket < $3";

impl PgStore {
    /// Grupos distintos de `key` entre los destinos del rango.
    async fn count_destination_groups(
        &self,
        key: &'static str,
        step: Step,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<i64, PortError> {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM (SELECT 1 FROM {DEST_FROM} GROUP BY {key}) AS g"
        )))
        .bind(step.as_str())
        .bind(from)
        .bind(to)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)
    }
}

#[async_trait]
impl DestinationReader for PgStore {
    async fn countries(
        &self,
        step: Step,
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<CountryStat>, PortError> {
        let from = step.floor(range.from);
        let total = self
            .count_destination_groups("i.country", step, from, range.to)
            .await?;
        let rows: Vec<(Option<String>, i64, i64, i64, i64)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT i.country, sum(d.bytes)::bigint, sum(d.packets)::bigint,
                        sum(d.flows)::bigint, count(DISTINCT d.ip)
                 FROM {DEST_FROM}
                 GROUP BY i.country
                 ORDER BY sum(d.bytes) DESC, i.country NULLS LAST
                 LIMIT $4 OFFSET $5"
            )))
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
            .map(|(country, bytes, packets, flows, ips)| CountryStat {
                country,
                bytes: to_u64(bytes),
                packets: to_u64(packets),
                flows: to_u64(flows),
                ips: to_u64(ips),
            })
            .collect();
        Ok(page_of(items, page, total))
    }

    async fn asns(
        &self,
        step: Step,
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<AsnStat>, PortError> {
        let from = step.floor(range.from);
        let total = self
            .count_destination_groups("i.asn", step, from, range.to)
            .await?;
        let rows: Vec<(Option<i64>, Option<String>, i64, i64, i64, i64)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT i.asn, max(i.as_org), sum(d.bytes)::bigint, sum(d.packets)::bigint,
                        sum(d.flows)::bigint, count(DISTINCT d.ip)
                 FROM {DEST_FROM}
                 GROUP BY i.asn
                 ORDER BY sum(d.bytes) DESC, i.asn NULLS LAST
                 LIMIT $4 OFFSET $5"
            )))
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
            .map(|(asn, as_org, bytes, packets, flows, ips)| AsnStat {
                asn: asn.and_then(|a| u32::try_from(a).ok()),
                as_org,
                bytes: to_u64(bytes),
                packets: to_u64(packets),
                flows: to_u64(flows),
                ips: to_u64(ips),
            })
            .collect();
        Ok(page_of(items, page, total))
    }

    async fn domains(
        &self,
        range: &TimeRange,
        clients: &[IpAddr],
        page: PageRequest,
    ) -> Result<Page<DomainStat>, PortError> {
        const WHERE: &str = "ts >= $1 AND ts < $2
            AND (cardinality($3::text[]) = 0 OR client_ip = ANY($3::text[]::inet[]))";
        let clients = texts(clients);
        let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(DISTINCT qname) FROM dns_query WHERE {WHERE}"
        )))
        .bind(range.from)
        .bind(range.to)
        .bind(&clients)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;
        let rows: Vec<(String, i64, i64, DateTime<Utc>)> =
            sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT qname, count(*), count(DISTINCT client_ip), max(ts)
                 FROM dns_query WHERE {WHERE}
                 GROUP BY qname
                 ORDER BY count(*) DESC, qname
                 LIMIT $4 OFFSET $5"
            )))
            .bind(range.from)
            .bind(range.to)
            .bind(&clients)
            .bind(sql_int(page.limit()))
            .bind(sql_int(page.offset()))
            .fetch_all(&self.pool)
            .await
            .map_err(PortError::new)?;
        let items = rows
            .into_iter()
            .map(|(domain, queries, clients, last_ts)| DomainStat {
                domain,
                queries: to_u64(queries),
                clients: to_u64(clients),
                last_ts,
            })
            .collect();
        Ok(page_of(items, page, total))
    }
}

// ----------------------------------------------------------- dispositivos

#[derive(sqlx::FromRow)]
struct DeviceRow {
    mac: String,
    ip: Option<String>,
    hostname: Option<String>,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    total_bytes: i64,
    leased: bool,
}

const DEVICE_COLUMNS: &str =
    "mac, host(ip) AS ip, hostname, first_seen, last_seen, total_bytes, leased";

impl TryFrom<DeviceRow> for Device {
    type Error = PortError;

    fn try_from(r: DeviceRow) -> Result<Self, PortError> {
        Ok(Device {
            mac: r.mac,
            ip: r.ip.as_deref().map(parse_ip).transpose()?,
            hostname: r.hostname,
            first_seen: r.first_seen,
            last_seen: r.last_seen,
            total_bytes: to_u64(r.total_bytes),
            leased: r.leased,
        })
    }
}

#[async_trait]
impl DeviceReader for PgStore {
    async fn list(&self, page: PageRequest) -> Result<Page<Device>, PortError> {
        let total: i64 = sqlx::query_scalar("SELECT count(*) FROM device")
            .fetch_one(&self.pool)
            .await
            .map_err(PortError::new)?;
        let rows: Vec<DeviceRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM device ORDER BY last_seen DESC, mac
             LIMIT $1 OFFSET $2"
        )))
        .bind(sql_int(page.limit()))
        .bind(sql_int(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        let items = rows
            .into_iter()
            .map(Device::try_from)
            .collect::<Result<_, _>>()?;
        Ok(page_of(items, page, total))
    }

    async fn get(&self, mac: &str) -> Result<Option<Device>, PortError> {
        let row: Option<DeviceRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {DEVICE_COLUMNS} FROM device WHERE mac = $1"
        )))
        .bind(mac)
        .fetch_optional(&self.pool)
        .await
        .map_err(PortError::new)?;
        row.map(Device::try_from).transpose()
    }

    async fn ips(&self, mac: &str, range: &TimeRange) -> Result<Vec<IpAddr>, PortError> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT host(ip) FROM traffic_host
                 WHERE mac = $1 AND step = 'hour' AND bucket < $3
                   AND bucket >= date_trunc('hour', $2::timestamptz)
             UNION SELECT host(ip) FROM lease_event WHERE mac = $1 AND ts < $3
             UNION SELECT host(ip) FROM device WHERE mac = $1 AND ip IS NOT NULL",
        )
        .bind(mac)
        .bind(range.from)
        .bind(range.to)
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        let unique: HashSet<String> = rows.into_iter().collect();
        let mut ips = unique
            .iter()
            .map(|ip| parse_ip(ip))
            .collect::<Result<Vec<_>, _>>()?;
        ips.sort();
        Ok(ips)
    }

    async fn totals(
        &self,
        mac: &str,
        step: Step,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<BTreeMap<DateTime<Utc>, TotalRow>, PortError> {
        let rows: Vec<(DateTime<Utc>, i64, i64, i64, i64, i64)> = sqlx::query_as(
            "SELECT bucket, sum(up_bytes)::bigint, sum(down_bytes)::bigint,
                    sum(up_packets)::bigint, sum(down_packets)::bigint, sum(flows)::bigint
             FROM traffic_host
             WHERE mac = $1 AND step = $2 AND bucket >= $3 AND bucket < $4
             GROUP BY bucket",
        )
        .bind(mac)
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

    async fn alerts(
        &self,
        ips: &[IpAddr],
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<AlertRecord>, PortError> {
        const WHERE: &str = "ts >= $1 AND ts < $2
            AND (ip = ANY($3::text[]::inet[]) OR target = ANY($3::text[]::inet[]))";
        let ips = texts(ips);
        let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM alert WHERE {WHERE}"
        )))
        .bind(range.from)
        .bind(range.to)
        .bind(&ips)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;
        let rows: Vec<AlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {ALERT_COLUMNS} FROM alert WHERE {WHERE}
             ORDER BY ts DESC, alert_id LIMIT $4 OFFSET $5"
        )))
        .bind(range.from)
        .bind(range.to)
        .bind(&ips)
        .bind(sql_int(page.limit()))
        .bind(sql_int(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        let items = rows
            .into_iter()
            .map(AlertRecord::try_from)
            .collect::<Result<_, _>>()?;
        Ok(page_of(items, page, total))
    }
}

// ----------------------------------------------------------------- resumen

#[async_trait]
impl OverviewReader for PgStore {
    async fn overview(&self, step: Step, range: &TimeRange) -> Result<Overview, PortError> {
        let (new_alerts, attacks, pending): (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*) FILTER (WHERE ts >= $1 AND ts < $2 AND status = 'nueva'),
                    count(*) FILTER (WHERE ts >= $1 AND ts < $2),
                    count(*) FILTER (WHERE status = 'nueva')
             FROM alert",
        )
        .bind(range.from)
        .bind(range.to)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;

        let by_label: Vec<(String, i64)> = sqlx::query_as(
            "SELECT label, count(*) FROM alert WHERE ts >= $1 AND ts < $2
             GROUP BY label ORDER BY count(*) DESC, label",
        )
        .bind(range.from)
        .bind(range.to)
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        let attacks_by_label = by_label
            .into_iter()
            .map(|(label, n)| {
                let label = label.parse::<AttackLabel>().map_err(PortError::new)?;
                Ok((label, to_u64(n)))
            })
            .collect::<Result<Vec<_>, PortError>>()?;

        let from = step.floor(range.from);
        let total_bytes: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(up_bytes + down_bytes), 0)::bigint FROM traffic_total
             WHERE step = $1 AND bucket >= $2 AND bucket < $3",
        )
        .bind(step.as_str())
        .bind(from)
        .bind(range.to)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;
        let active_devices: i64 = sqlx::query_scalar(
            "SELECT count(DISTINCT mac) FROM traffic_host
             WHERE step = $1 AND bucket >= $2 AND bucket < $3",
        )
        .bind(step.as_str())
        .bind(from)
        .bind(range.to)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;

        Ok(Overview {
            new_alerts: to_u64(new_alerts),
            pending_alerts: to_u64(pending),
            attacks: to_u64(attacks),
            attacks_by_label,
            total_bytes: to_u64(total_bytes),
            active_devices: to_u64(active_devices),
        })
    }
}

// ------------------------------------------------------------- exportación

#[async_trait]
impl ExportReader for PgStore {
    async fn reviewed(&self, range: &TimeRange, limit: u32) -> Result<Vec<ExportItem>, PortError> {
        let rows: Vec<AlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {ALERT_COLUMNS} FROM alert
             WHERE ts >= $1 AND ts < $2 AND status IN ('revisada', 'falsa_alarma')
             ORDER BY ts, alert_id LIMIT $3"
        )))
        .bind(range.from)
        .bind(range.to)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;

        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let record = AlertRecord::try_from(row)?;
            let id = record.alert.alert_id;
            // La misma unión que `GET /alerts/{id}/flows`, sin paginar.
            let flows: Vec<FlowAlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT {FLOW_ALERT_COLUMNS} FROM flow_alert f
                 WHERE f.alert_id = $1 OR f.flow_id = ANY($2::uuid[])
                 ORDER BY f.ts, f.flow_id"
            )))
            .bind(id)
            .bind(&record.alert.flow_ids)
            .fetch_all(&self.pool)
            .await
            .map_err(PortError::new)?;
            let events: Vec<EventRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT {EVENT_COLUMNS} FROM alert_event WHERE alert_id = $1 ORDER BY at, id"
            )))
            .bind(id)
            .fetch_all(&self.pool)
            .await
            .map_err(PortError::new)?;
            items.push(ExportItem {
                record,
                flows: flows
                    .into_iter()
                    .map(FlowAlert::try_from)
                    .collect::<Result<_, _>>()?,
                events: events
                    .into_iter()
                    .map(AlertEvent::try_from)
                    .collect::<Result<_, _>>()?,
            });
        }
        Ok(items)
    }
}

// --------------------------------------------------------------- retención

impl PgStore {
    async fn delete_before(
        &self,
        sql: &'static str,
        limit: DateTime<Utc>,
    ) -> Result<u64, PortError> {
        sqlx::query(sql)
            .bind(limit)
            .execute(&self.pool)
            .await
            .map(|r| r.rows_affected())
            .map_err(PortError::new)
    }
}

const MINUTE_PURGE: [&str; 4] = [
    "DELETE FROM traffic_total WHERE step = 'minute' AND bucket < $1",
    "DELETE FROM traffic_host WHERE step = 'minute' AND bucket < $1",
    "DELETE FROM traffic_conversation WHERE step = 'minute' AND bucket < $1",
    "DELETE FROM traffic_destination WHERE step = 'minute' AND bucket < $1",
];

const HOUR_PURGE: [&str; 4] = [
    "DELETE FROM traffic_total WHERE step = 'hour' AND bucket < $1",
    "DELETE FROM traffic_host WHERE step = 'hour' AND bucket < $1",
    "DELETE FROM traffic_conversation WHERE step = 'hour' AND bucket < $1",
    "DELETE FROM traffic_destination WHERE step = 'hour' AND bucket < $1",
];

#[async_trait]
impl RetentionStore for PgStore {
    async fn purge(&self, now: DateTime<Utc>) -> Result<PurgeReport, PortError> {
        let raw = now - retention::RAW;
        let mut report = PurgeReport {
            traffic_flows: self
                .delete_before("DELETE FROM traffic_flow WHERE last_ts < $1", raw)
                .await?,
            dns_queries: self
                .delete_before("DELETE FROM dns_query WHERE ts < $1", raw)
                .await?,
            sessions: self
                .delete_before("DELETE FROM session WHERE expires_at < $1", now)
                .await?,
            ..PurgeReport::default()
        };
        for sql in MINUTE_PURGE {
            report.minute_rows += self
                .delete_before(sql, now - retention::MINUTE_SUMMARIES)
                .await?;
        }
        for sql in HOUR_PURGE {
            report.hour_rows += self
                .delete_before(sql, now - retention::HOUR_SUMMARIES)
                .await?;
        }
        Ok(report)
    }
}
