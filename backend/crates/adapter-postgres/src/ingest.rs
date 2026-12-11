//! `IngestStore` sobre PostgreSQL: guarda cada lote y la posición del fichero
//! en una sola transacción.
//!
//! Idempotencia: cada fila tiene su id como clave primaria y se inserta con
//! `ON CONFLICT DO NOTHING`. Releer un fichero no duplica nada.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_application::PortError;
use nids_application::ports::{CommitOutcome, IngestStore};
use nids_domain::contract::{Alert, FlowAlert};
use nids_domain::ingest::{Batch, ContractFile, Cursor};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::PgStore;

#[async_trait]
impl IngestStore for PgStore {
    async fn cursor(&self, file: ContractFile) -> Result<Cursor, PortError> {
        let row: Option<(i64, Option<String>)> = sqlx::query_as(
            "SELECT byte_offset, fingerprint FROM ingest_offset WHERE file_name = $1",
        )
        .bind(file.file_name())
        .fetch_optional(&self.pool)
        .await
        .map_err(PortError::new)?;
        Ok(match row {
            Some((offset, fingerprint)) => Cursor {
                offset: u64::try_from(offset).unwrap_or(0),
                fingerprint,
            },
            None => Cursor::start(),
        })
    }

    async fn commit(
        &self,
        file: ContractFile,
        next: &Cursor,
        batch: Batch,
        line_seen_at: Option<DateTime<Utc>>,
    ) -> Result<CommitOutcome, PortError> {
        // `begin()` abre la transacción. Si algo falla y salimos con `?`, el
        // valor `tx` se destruye sin `commit()` y PostgreSQL deshace todo.
        let mut tx = self.pool.begin().await.map_err(PortError::new)?;
        let outcome = match batch {
            Batch::Alerts(alerts) => insert_alerts(&mut tx, alerts).await?,
            Batch::AlertFlows(flows) => insert_flow_alerts(&mut tx, &flows).await?,
            Batch::TrafficFlows(flows) => {
                crate::traffic::insert_traffic_flows(&mut tx, &flows, &self.lan).await?
            }
            Batch::Dns(queries) => crate::network::insert_dns(&mut tx, &queries).await?,
            Batch::Leases(leases) => crate::network::insert_leases(&mut tx, &leases).await?,
        };
        save_cursor(&mut tx, file, next, line_seen_at).await?;
        tx.commit().await.map_err(PortError::new)?;
        Ok(outcome)
    }
}

async fn save_cursor(
    tx: &mut Transaction<'_, Postgres>,
    file: ContractFile,
    next: &Cursor,
    line_seen_at: Option<DateTime<Utc>>,
) -> Result<(), PortError> {
    let offset = i64::try_from(next.offset).map_err(PortError::new)?;
    sqlx::query(
        "INSERT INTO ingest_offset (file_name, byte_offset, fingerprint, last_line_at, updated_at)
         VALUES ($1, $2, $3, $4, now())
         ON CONFLICT (file_name) DO UPDATE SET
             byte_offset  = EXCLUDED.byte_offset,
             fingerprint  = EXCLUDED.fingerprint,
             last_line_at = COALESCE(EXCLUDED.last_line_at, ingest_offset.last_line_at),
             updated_at   = now()",
    )
    .bind(file.file_name())
    .bind(offset)
    .bind(next.fingerprint.as_deref())
    .bind(line_seen_at)
    .execute(&mut **tx)
    .await
    .map_err(PortError::new)?;
    Ok(())
}

/// Las alertas son pocas: se insertan de una en una para saber cuáles son
/// nuevas (`RETURNING`) y avisar de ellas por el canal en tiempo real.
async fn insert_alerts(
    tx: &mut Transaction<'_, Postgres>,
    alerts: Vec<Alert>,
) -> Result<CommitOutcome, PortError> {
    let mut outcome = CommitOutcome::default();
    for a in alerts {
        let ports: Vec<i32> = a.dst_ports.iter().map(|p| i32::from(*p)).collect();
        let inserted: Option<(Uuid,)> = sqlx::query_as(
            "INSERT INTO alert (alert_id, ts, label, role, ip, target, flows, confidence,
                                first_ts, last_ts, dst_ports, peers, flow_ids)
             VALUES ($1, $2, $3, $4, $5::inet, $6::inet, $7, $8, $9, $10, $11, $12, $13)
             ON CONFLICT (alert_id) DO NOTHING
             RETURNING alert_id",
        )
        .bind(a.alert_id)
        .bind(a.ts)
        .bind(a.label.as_str())
        .bind(a.role.as_str())
        .bind(a.ip.to_string())
        .bind(a.target.map(|t| t.to_string()))
        .bind(i32::try_from(a.flows).unwrap_or(i32::MAX))
        .bind(a.confidence)
        .bind(a.first_ts)
        .bind(a.last_ts)
        .bind(ports)
        .bind(i32::try_from(a.peers).unwrap_or(i32::MAX))
        .bind(&a.flow_ids)
        .fetch_optional(&mut **tx)
        .await
        .map_err(PortError::new)?;
        if inserted.is_some() {
            outcome.inserted += 1;
            outcome.new_alerts.push(a);
        }
    }
    Ok(outcome)
}

/// Los flujos pueden ser miles: se envían todos en una sola sentencia.
/// `UNNEST` convierte varias listas (una por columna) en filas.
async fn insert_flow_alerts(
    tx: &mut Transaction<'_, Postgres>,
    flows: &[FlowAlert],
) -> Result<CommitOutcome, PortError> {
    if flows.is_empty() {
        return Ok(CommitOutcome::default());
    }
    let result = sqlx::query(
        "INSERT INTO flow_alert (flow_id, alert_id, ts, src_ip, src_port, dst_ip, dst_port,
                                 protocol, label, confidence)
         SELECT * FROM UNNEST($1::uuid[], $2::uuid[], $3::timestamptz[], $4::text[]::inet[],
                              $5::int[], $6::text[]::inet[], $7::int[], $8::smallint[],
                              $9::text[], $10::float8[])
         ON CONFLICT (flow_id) DO NOTHING",
    )
    .bind(flows.iter().map(|f| f.flow_id).collect::<Vec<_>>())
    .bind(flows.iter().map(|f| f.alert_id).collect::<Vec<_>>())
    .bind(flows.iter().map(|f| f.ts).collect::<Vec<_>>())
    .bind(
        flows
            .iter()
            .map(|f| f.src_ip.to_string())
            .collect::<Vec<_>>(),
    )
    .bind(
        flows
            .iter()
            .map(|f| i32::from(f.src_port))
            .collect::<Vec<_>>(),
    )
    .bind(
        flows
            .iter()
            .map(|f| f.dst_ip.to_string())
            .collect::<Vec<_>>(),
    )
    .bind(
        flows
            .iter()
            .map(|f| i32::from(f.dst_port))
            .collect::<Vec<_>>(),
    )
    .bind(
        flows
            .iter()
            .map(|f| i16::from(f.protocol))
            .collect::<Vec<_>>(),
    )
    .bind(flows.iter().map(|f| f.label.as_str()).collect::<Vec<_>>())
    .bind(flows.iter().map(|f| f.confidence).collect::<Vec<_>>())
    .execute(&mut **tx)
    .await
    .map_err(PortError::new)?;
    Ok(CommitOutcome {
        inserted: result.rows_affected(),
        new_alerts: Vec::new(),
    })
}
