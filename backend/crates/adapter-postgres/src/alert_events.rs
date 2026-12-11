//! Cambios de estado y notas desde el panel (`AlertWriter`).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_application::PortError;
use nids_application::alerts::AlertWriter;
use nids_domain::alert::{AlertEvent, AlertRecord, AlertStatus, EventKind};
use uuid::Uuid;

use crate::PgStore;
use crate::alerts::{ALERT_COLUMNS, AlertRow};

#[derive(sqlx::FromRow)]
pub(crate) struct EventRow {
    id: i64,
    alert_id: Uuid,
    kind: String,
    status: Option<String>,
    note: Option<String>,
    username: String,
    at: DateTime<Utc>,
}

impl TryFrom<EventRow> for AlertEvent {
    type Error = PortError;

    fn try_from(r: EventRow) -> Result<Self, PortError> {
        Ok(AlertEvent {
            id: r.id,
            alert_id: r.alert_id,
            kind: r.kind.parse().map_err(PortError::new)?,
            status: r
                .status
                .map(|s| s.parse::<AlertStatus>())
                .transpose()
                .map_err(PortError::new)?,
            note: r.note,
            username: r.username,
            at: r.at,
        })
    }
}

pub(crate) const EVENT_COLUMNS: &str = "id, alert_id, kind, status, note, username, at";

#[async_trait]
impl AlertWriter for PgStore {
    async fn change_status(
        &self,
        id: Uuid,
        status: AlertStatus,
        note: Option<&str>,
        username: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<(AlertRecord, AlertEvent)>, PortError> {
        // Una transacción: o se guardan el estado y su entrada del historial,
        // o ninguno de los dos.
        let mut tx = self.pool.begin().await.map_err(PortError::new)?;
        let row: Option<AlertRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "UPDATE alert SET status = $2 WHERE alert_id = $1 RETURNING {ALERT_COLUMNS}"
        )))
        .bind(id)
        .bind(status.as_str())
        .fetch_optional(&mut *tx)
        .await
        .map_err(PortError::new)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let event: EventRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "INSERT INTO alert_event (alert_id, kind, status, note, username, at)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING {EVENT_COLUMNS}"
        )))
        .bind(id)
        .bind(EventKind::Estado.as_str())
        .bind(status.as_str())
        .bind(note)
        .bind(username)
        .bind(at)
        .fetch_one(&mut *tx)
        .await
        .map_err(PortError::new)?;
        tx.commit().await.map_err(PortError::new)?;
        Ok(Some((
            AlertRecord::try_from(row)?,
            AlertEvent::try_from(event)?,
        )))
    }

    async fn add_note(
        &self,
        id: Uuid,
        note: &str,
        username: &str,
        at: DateTime<Utc>,
    ) -> Result<Option<AlertEvent>, PortError> {
        // `INSERT ... SELECT ... WHERE EXISTS`: si la alerta no existe no se
        // inserta nada y no hace falta capturar el error de clave foránea.
        let event: Option<EventRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "INSERT INTO alert_event (alert_id, kind, note, username, at)
             SELECT $1, $2, $3, $4, $5
             WHERE EXISTS (SELECT 1 FROM alert WHERE alert_id = $1)
             RETURNING {EVENT_COLUMNS}"
        )))
        .bind(id)
        .bind(EventKind::Nota.as_str())
        .bind(note)
        .bind(username)
        .bind(at)
        .fetch_optional(&self.pool)
        .await
        .map_err(PortError::new)?;
        event.map(AlertEvent::try_from).transpose()
    }

    async fn events(&self, id: Uuid) -> Result<Vec<AlertEvent>, PortError> {
        let rows: Vec<EventRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {EVENT_COLUMNS} FROM alert_event WHERE alert_id = $1 ORDER BY at, id"
        )))
        .bind(id)
        .fetch_all(&self.pool)
        .await
        .map_err(PortError::new)?;
        rows.into_iter().map(AlertEvent::try_from).collect()
    }
}
