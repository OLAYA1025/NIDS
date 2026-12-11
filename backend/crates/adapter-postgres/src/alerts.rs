//! Lectura de alertas y de sus flujos (`AlertReader`).

use std::net::IpAddr;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_application::PortError;
use nids_application::alerts::AlertReader;
use nids_domain::alert::{AlertFilter, AlertRecord};
use nids_domain::contract::{Alert, FlowAlert};
use nids_domain::query::{Page, PageRequest};
use uuid::Uuid;

use crate::PgStore;

/// Columnas de `alert`, con las IPs pasadas a texto (`host(...)`).
pub(crate) const ALERT_COLUMNS: &str = "alert_id, ts, label, role, host(ip) AS ip, \
     host(target) AS target, flows, confidence, first_ts, last_ts, dst_ports, peers, \
     flow_ids, status";

/// Una fila de `alert` tal como la devuelve PostgreSQL. `FromRow` la rellena
/// por nombre de columna.
#[derive(sqlx::FromRow)]
pub(crate) struct AlertRow {
    alert_id: Uuid,
    ts: DateTime<Utc>,
    label: String,
    role: String,
    ip: String,
    target: Option<String>,
    flows: i32,
    confidence: f64,
    first_ts: DateTime<Utc>,
    last_ts: DateTime<Utc>,
    dst_ports: Vec<i32>,
    peers: i32,
    flow_ids: Vec<Uuid>,
    status: String,
}

impl TryFrom<AlertRow> for AlertRecord {
    type Error = PortError;

    fn try_from(r: AlertRow) -> Result<Self, PortError> {
        Ok(AlertRecord {
            alert: Alert {
                alert_id: r.alert_id,
                ts: r.ts,
                label: r.label.parse().map_err(PortError::new)?,
                role: r.role.parse().map_err(PortError::new)?,
                ip: parse_ip(&r.ip)?,
                target: r.target.as_deref().map(parse_ip).transpose()?,
                flows: u32::try_from(r.flows).map_err(PortError::new)?,
                confidence: r.confidence,
                first_ts: r.first_ts,
                last_ts: r.last_ts,
                dst_ports: r
                    .dst_ports
                    .into_iter()
                    .map(|p| u16::try_from(p).map_err(PortError::new))
                    .collect::<Result<_, _>>()?,
                peers: u32::try_from(r.peers).map_err(PortError::new)?,
                flow_ids: r.flow_ids,
            },
            status: r.status.parse().map_err(PortError::new)?,
        })
    }
}

#[derive(sqlx::FromRow)]
pub(crate) struct FlowAlertRow {
    flow_id: Uuid,
    alert_id: Option<Uuid>,
    ts: DateTime<Utc>,
    src_ip: String,
    src_port: i32,
    dst_ip: String,
    dst_port: i32,
    protocol: i16,
    label: String,
    confidence: f64,
}

pub(crate) const FLOW_ALERT_COLUMNS: &str = "f.flow_id, f.alert_id, f.ts, host(f.src_ip) AS src_ip, \
     f.src_port, host(f.dst_ip) AS dst_ip, f.dst_port, f.protocol, f.label, f.confidence";

impl TryFrom<FlowAlertRow> for FlowAlert {
    type Error = PortError;

    fn try_from(r: FlowAlertRow) -> Result<Self, PortError> {
        Ok(FlowAlert {
            flow_id: r.flow_id,
            ts: r.ts,
            src_ip: parse_ip(&r.src_ip)?,
            src_port: u16::try_from(r.src_port).map_err(PortError::new)?,
            dst_ip: parse_ip(&r.dst_ip)?,
            dst_port: u16::try_from(r.dst_port).map_err(PortError::new)?,
            protocol: u8::try_from(r.protocol).map_err(PortError::new)?,
            label: r.label.parse().map_err(PortError::new)?,
            confidence: r.confidence,
            alert_id: r.alert_id,
        })
    }
}

pub(crate) fn parse_ip(text: &str) -> Result<IpAddr, PortError> {
    text.parse::<IpAddr>().map_err(PortError::new)
}

/// `u64` -> `i64` para `LIMIT`/`OFFSET` (PostgreSQL no tiene enteros sin signo).
pub(crate) fn sql_int(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// Condición común a la lista y al recuento. Los filtros vacíos (`NULL`) no
/// filtran: así la consulta es fija y no hay que montar SQL a trozos.
const ALERT_WHERE: &str = "ts >= $1 AND ts < $2
      AND ($3::text IS NULL OR status = $3)
      AND ($4::text IS NULL OR label = $4)
      AND ($5::inet IS NULL OR ip = $5::inet OR target = $5::inet)";

#[async_trait]
impl AlertReader for PgStore {
    async fn list(
        &self,
        filter: &AlertFilter,
        page: PageRequest,
    ) -> Result<Page<AlertRecord>, PortError> {
        let status = filter.status.map(|s| s.as_str());
        let label = filter.label.map(|l| l.as_str());
        let ip = filter.ip.map(|ip| ip.to_string());

        let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM alert WHERE {ALERT_WHERE}"
        )))
        .bind(filter.range.from)
        .bind(filter.range.to)
        .bind(status)
        .bind(label)
        .bind(ip.as_deref())
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;

        let rows: Vec<AlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {ALERT_COLUMNS} FROM alert WHERE {ALERT_WHERE}
             ORDER BY ts DESC, alert_id LIMIT $6 OFFSET $7"
        )))
        .bind(filter.range.from)
        .bind(filter.range.to)
        .bind(status)
        .bind(label)
        .bind(ip.as_deref())
        .bind(sql_int(page.limit()))
        .bind(sql_int(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;

        Ok(Page {
            items: rows
                .into_iter()
                .map(AlertRecord::try_from)
                .collect::<Result<_, _>>()?,
            page: page.page,
            page_size: page.page_size,
            total: u64::try_from(total).unwrap_or(0),
        })
    }

    async fn get(&self, id: Uuid) -> Result<Option<AlertRecord>, PortError> {
        let row: Option<AlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {ALERT_COLUMNS} FROM alert WHERE alert_id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(PortError::new)?;
        row.map(AlertRecord::try_from).transpose()
    }

    async fn flows(&self, id: Uuid, page: PageRequest) -> Result<Page<FlowAlert>, PortError> {
        // La unión del contrato: flujos de su `flow_ids` + flujos con su
        // `alert_id`. Cada flujo es una fila de `flow_alert` (clave primaria
        // `flow_id`), así que el `OR` no puede repetir ninguno.
        const UNION_WHERE: &str = "f.alert_id = $1
             OR f.flow_id = ANY(COALESCE((SELECT flow_ids FROM alert WHERE alert_id = $1), '{}'))";

        let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM flow_alert f WHERE {UNION_WHERE}"
        )))
        .bind(id)
        .fetch_one(&self.pool)
        .await
        .map_err(PortError::new)?;

        let rows: Vec<FlowAlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {FLOW_ALERT_COLUMNS} FROM flow_alert f WHERE {UNION_WHERE}
             ORDER BY f.ts, f.flow_id LIMIT $2 OFFSET $3"
        )))
        .bind(id)
        .bind(sql_int(page.limit()))
        .bind(sql_int(page.offset()))
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;

        Ok(Page {
            items: rows
                .into_iter()
                .map(FlowAlert::try_from)
                .collect::<Result<_, _>>()?,
            page: page.page,
            page_size: page.page_size,
            total: u64::try_from(total).unwrap_or(0),
        })
    }
}
