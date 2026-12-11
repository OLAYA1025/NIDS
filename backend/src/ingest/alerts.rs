//! `alerts.jsonl` (ataques) y `alerts.flows.jsonl` (flujos marcados).

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use super::ContractFile;

pub struct Alerts;

#[derive(Deserialize)]
pub struct AlertLine {
    alert_id: Uuid,
    ts: DateTime<Utc>,
    label: String,
    role: String,
    ip: IpAddr,
    target: Option<IpAddr>,
    flows: i64,
    confidence: f64,
    first_ts: DateTime<Utc>,
    last_ts: DateTime<Utc>,
    dst_ports: Vec<i32>,
    peers: i64,
    flow_ids: Vec<Uuid>,
}

impl ContractFile for Alerts {
    const NAME: &'static str = "alerts.jsonl";
    const SCHEMA: &'static str = include_str!("../../../contract/v1/alert.schema.json");
    type Line = AlertLine;

    fn ts(line: &AlertLine) -> DateTime<Utc> {
        line.ts
    }

    async fn insert(connection: &mut PgConnection, lines: &[AlertLine]) -> sqlx::Result<Vec<Uuid>> {
        let mut new = Vec::new();
        // Una a una: son pocas, y `unnest` no admite una lista dentro de cada fila.
        for line in lines {
            let inserted = sqlx::query_scalar!(
                "INSERT INTO alert (alert_id, ts, label, role, ip, target, flows, confidence,
                                    first_ts, last_ts, dst_ports, peers, flow_ids)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
                 ON CONFLICT DO NOTHING
                 RETURNING alert_id",
                line.alert_id,
                line.ts,
                line.label,
                line.role,
                line.ip as _,
                line.target as _,
                line.flows,
                line.confidence,
                line.first_ts,
                line.last_ts,
                &line.dst_ports,
                line.peers,
                &line.flow_ids,
            )
            .fetch_optional(&mut *connection)
            .await?;
            new.extend(inserted);
        }
        Ok(new)
    }
}

pub struct FlowAlerts;

#[derive(Deserialize)]
pub struct FlowAlertLine {
    flow_id: Uuid,
    ts: DateTime<Utc>,
    src_ip: IpAddr,
    src_port: i32,
    dst_ip: IpAddr,
    dst_port: i32,
    protocol: i16,
    label: String,
    confidence: f64,
    alert_id: Option<Uuid>,
}

impl ContractFile for FlowAlerts {
    const NAME: &'static str = "alerts.flows.jsonl";
    const SCHEMA: &'static str = include_str!("../../../contract/v1/flow_alert.schema.json");
    type Line = FlowAlertLine;

    fn ts(line: &FlowAlertLine) -> DateTime<Utc> {
        line.ts
    }

    async fn insert(
        connection: &mut PgConnection,
        lines: &[FlowAlertLine],
    ) -> sqlx::Result<Vec<Uuid>> {
        // Un ataque trae miles de flujos: van todos en una sola consulta.
        fn column<T>(lines: &[FlowAlertLine], get: impl Fn(&FlowAlertLine) -> T) -> Vec<T> {
            lines.iter().map(get).collect()
        }
        sqlx::query!(
            "INSERT INTO flow_alert (flow_id, ts, src_ip, src_port, dst_ip, dst_port,
                                     protocol, label, confidence, alert_id)
             SELECT * FROM unnest($1::uuid[], $2::timestamptz[], $3::inet[], $4::int[],
                                  $5::inet[], $6::int[], $7::smallint[], $8::text[],
                                  $9::float8[], $10::uuid[])
             ON CONFLICT DO NOTHING",
            &column(lines, |line| line.flow_id),
            &column(lines, |line| line.ts),
            &column(lines, |line| line.src_ip) as _,
            &column(lines, |line| line.src_port),
            &column(lines, |line| line.dst_ip) as _,
            &column(lines, |line| line.dst_port),
            &column(lines, |line| line.protocol),
            &column(lines, |line| line.label.clone()),
            &column(lines, |line| line.confidence),
            &column(lines, |line| line.alert_id) as _,
        )
        .execute(connection)
        .await?;
        Ok(Vec::new())
    }
}
