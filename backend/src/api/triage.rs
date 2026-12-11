//! Lo que la persona hace con una alerta: cambiar su estado, apuntar notas y ver
//! el historial. Los datos del modelo no se tocan.

use axum::extract::State;
use axum::http::StatusCode;
use axum::{Extension, Json};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use super::alerts::{self, AlertDetail, AlertStatus};
use super::auth::Session;
use super::error::{ApiError, ErrorBody};
use super::params::{self, Page, PageRequest, Path, Query, RangeFilter, check_range};
use crate::events::{AlertChange, AlertEvents};

const MAX_NOTE_CHARS: usize = 2000;

// `deny_unknown_fields`: quien intente cambiar un dato del modelo debe enterarse.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusChange {
    status: AlertStatus,
    #[schema(min_length = 1, max_length = 2000)]
    note: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewNote {
    #[schema(min_length = 1, max_length = 2000)]
    note: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    CambioEstado,
    Nota,
}

#[derive(Serialize, ToSchema)]
pub struct AlertEvent {
    event_id: i64,
    #[serde(serialize_with = "super::time::millis")]
    ts: DateTime<Utc>,
    kind: EventKind,
    username: String,
    /// Estado anterior; `null` si solo es una nota.
    #[schema(required = true)]
    from_status: Option<AlertStatus>,
    #[schema(required = true)]
    to_status: Option<AlertStatus>,
    #[schema(required = true)]
    note: Option<String>,
}

struct EventRow {
    event_id: i64,
    ts: DateTime<Utc>,
    username: String,
    from_status: Option<AlertStatus>,
    to_status: Option<AlertStatus>,
    note: Option<String>,
}

impl From<EventRow> for AlertEvent {
    fn from(row: EventRow) -> Self {
        Self {
            event_id: row.event_id,
            ts: row.ts,
            kind: match row.to_status {
                Some(_) => EventKind::CambioEstado,
                None => EventKind::Nota,
            },
            username: row.username,
            from_status: row.from_status,
            to_status: row.to_status,
            note: row.note,
        }
    }
}

/// Cambiar el estado de una alerta
///
/// Queda en el historial. Repetir el estado que ya tiene no hace nada, salvo
/// apuntar la nota si la lleva.
#[utoipa::path(
    patch,
    path = "/alerts/{id}",
    operation_id = "update_alert_status",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "`alert_id` de la alerta")),
    request_body = StatusChange,
    responses(
        (status = 200, body = AlertDetail),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn change_status(
    State(pool): State<PgPool>,
    State(events): State<AlertEvents>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    params::Json(change): params::Json<StatusChange>,
) -> Result<Json<AlertDetail>, ApiError> {
    let note = change.note.map(clean_note).transpose()?;

    let mut transaction = pool.begin().await?;
    let current = lock_alert(&mut transaction, id).await?;
    let transition = (current != change.status).then_some((current, change.status));
    if transition.is_some() {
        sqlx::query!(
            "UPDATE alert SET status = $2 WHERE alert_id = $1",
            id,
            change.status as _
        )
        .execute(&mut *transaction)
        .await?;
    }
    if transition.is_some() || note.is_some() {
        record(&mut transaction, id, session.username(), transition, note).await?;
        transaction.commit().await?;
        events.send(AlertChange::Updated(id));
    }

    let alert = alerts::find(&pool, id).await?;
    alert.map(Json).ok_or(ApiError::NotFound)
}

/// Apuntar una nota sin cambiar el estado
#[utoipa::path(
    post,
    path = "/alerts/{id}/notes",
    operation_id = "add_alert_note",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "`alert_id` de la alerta")),
    request_body = NewNote,
    responses(
        (status = 201, body = AlertEvent),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn add_note(
    State(pool): State<PgPool>,
    State(events): State<AlertEvents>,
    Extension(session): Extension<Session>,
    Path(id): Path<Uuid>,
    params::Json(body): params::Json<NewNote>,
) -> Result<(StatusCode, Json<AlertEvent>), ApiError> {
    let note = clean_note(body.note)?;
    let mut transaction = pool.begin().await?;
    lock_alert(&mut transaction, id).await?;
    let event = record(&mut transaction, id, session.username(), None, Some(note)).await?;
    transaction.commit().await?;
    events.send(AlertChange::Updated(id));
    Ok((StatusCode::CREATED, Json(event)))
}

/// Historial de una alerta, de lo más antiguo a lo más nuevo
#[utoipa::path(
    get,
    path = "/alerts/{id}/events",
    operation_id = "list_alert_events",
    tag = "alertas",
    params(("id" = Uuid, Path, description = "`alert_id` de la alerta"), RangeFilter),
    responses(
        (status = 200, body = Page<AlertEvent>),
        (status = 400, body = ErrorBody),
        (status = 404, body = ErrorBody)
    )
)]
pub async fn history(
    State(pool): State<PgPool>,
    Path(id): Path<Uuid>,
    Query(filter): Query<RangeFilter>,
) -> Result<Json<Page<AlertEvent>>, ApiError> {
    let page = PageRequest::new(filter.page, filter.page_size)?;
    check_range(filter.from, filter.to)?;
    if !alerts::exists(&pool, id).await? {
        return Err(ApiError::NotFound);
    }

    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "total!" FROM alert_event
           WHERE alert_id = $1
             AND ($2::timestamptz IS NULL OR ts >= $2)
             AND ($3::timestamptz IS NULL OR ts < $3)"#,
        id,
        filter.from,
        filter.to
    )
    .fetch_one(&pool)
    .await?;
    let items = events_of(&pool, id, &filter, page.limit(), page.offset()).await?;
    Ok(Json(page.of(items, total)))
}

/// El historial de una alerta, de lo más antiguo a lo más nuevo.
pub async fn events_of(
    pool: &PgPool,
    id: Uuid,
    filter: &RangeFilter,
    limit: i64,
    offset: i64,
) -> sqlx::Result<Vec<AlertEvent>> {
    let rows = sqlx::query_as!(
        EventRow,
        r#"SELECT event_id, ts, username, from_status AS "from_status: AlertStatus",
                  to_status AS "to_status: AlertStatus", note
           FROM alert_event
           WHERE alert_id = $1
             AND ($2::timestamptz IS NULL OR ts >= $2)
             AND ($3::timestamptz IS NULL OR ts < $3)
           ORDER BY event_id
           LIMIT $4 OFFSET $5"#,
        id,
        filter.from,
        filter.to,
        limit,
        offset
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(AlertEvent::from).collect())
}

/// El estado actual. Bloquea la alerta hasta el final de la transacción, para que
/// dos cambios a la vez no cuenten la misma transición.
async fn lock_alert(connection: &mut PgConnection, id: Uuid) -> Result<AlertStatus, ApiError> {
    sqlx::query_scalar!(
        r#"SELECT status AS "status: AlertStatus" FROM alert WHERE alert_id = $1 FOR UPDATE"#,
        id
    )
    .fetch_optional(connection)
    .await?
    .ok_or(ApiError::NotFound)
}

async fn record(
    connection: &mut PgConnection,
    id: Uuid,
    username: &str,
    transition: Option<(AlertStatus, AlertStatus)>,
    note: Option<String>,
) -> sqlx::Result<AlertEvent> {
    let (from, to) = transition.unzip();
    let row = sqlx::query_as!(
        EventRow,
        r#"INSERT INTO alert_event (alert_id, username, from_status, to_status, note)
           VALUES ($1, $2, $3, $4, $5)
           RETURNING event_id, ts, username, from_status AS "from_status: AlertStatus",
                     to_status AS "to_status: AlertStatus", note"#,
        id,
        username,
        from as _,
        to as _,
        note
    )
    .fetch_one(connection)
    .await?;
    Ok(row.into())
}

fn clean_note(note: String) -> Result<String, ApiError> {
    let note = note.trim();
    // PostgreSQL no admite el carácter nulo en un texto.
    if note.is_empty() || note.contains('\0') || note.chars().count() > MAX_NOTE_CHARS {
        return Err(ApiError::Invalid(format!(
            "la nota debe tener entre 1 y {MAX_NOTE_CHARS} caracteres de texto"
        )));
    }
    Ok(note.to_owned())
}
