//! `GET /alerts/export`: las alertas ya juzgadas, para reentrenar el modelo.

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderName, header};
use chrono::{DateTime, Utc};
use futures_util::stream::try_unfold;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::alerts::{self, AlertDetail, Flow};
use super::error::{ApiError, ErrorBody};
use super::params::{Query, RangeFilter, check_range};
use super::triage::{self, AlertEvent};

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExportFilter {
    /// Alertas desde esta hora, incluida (ISO 8601). Sin ella, desde el principio.
    from: Option<DateTime<Utc>>,
    /// Hasta esta hora, sin incluirla (ISO 8601).
    to: Option<DateTime<Utc>>,
}

/// Una línea del fichero.
#[derive(Serialize, ToSchema)]
pub struct ExportedAlert {
    #[serde(flatten)]
    alert: AlertDetail,
    /// Todos los flujos del ataque, como en `/alerts/{id}/flows`.
    related_flows: Vec<Flow>,
    /// Su historial, con las notas y quién las escribió.
    events: Vec<AlertEvent>,
}

/// Descargar las alertas revisadas y las falsas alarmas
///
/// Un fichero JSONL: una alerta por línea, de la más antigua a la más nueva. Las
/// que siguen en `nueva` no salen.
#[utoipa::path(
    get,
    path = "/alerts/export",
    operation_id = "export_alerts",
    tag = "alertas",
    params(ExportFilter),
    responses(
        (status = 200, body = ExportedAlert, content_type = "application/x-ndjson"),
        (status = 400, body = ErrorBody)
    )
)]
pub async fn export(
    State(pool): State<PgPool>,
    Query(filter): Query<ExportFilter>,
) -> Result<([(HeaderName, &'static str); 2], Body), ApiError> {
    check_range(filter.from, filter.to)?;
    let ids = sqlx::query_scalar!(
        "SELECT alert_id FROM alert
         WHERE status <> 'nueva'
           AND ($1::timestamptz IS NULL OR ts >= $1)
           AND ($2::timestamptz IS NULL OR ts < $2)
         ORDER BY ts, alert_id",
        filter.from,
        filter.to
    )
    .fetch_all(&pool)
    .await?;

    // Línea a línea: un ataque puede tener miles de flujos. Si algo falla a medias,
    // se corta la conexión y el navegador da la descarga por fallida.
    let lines = try_unfold((pool, ids.into_iter()), |(pool, mut ids)| async {
        for id in ids.by_ref() {
            if let Some(line) = line(&pool, id).await? {
                return Ok(Some((line, (pool, ids))));
            }
        }
        Ok::<_, sqlx::Error>(None)
    });
    let headers = [
        (header::CONTENT_TYPE, "application/x-ndjson"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"nids-alertas.jsonl\"",
        ),
    ];
    Ok((headers, Body::from_stream(lines)))
}

async fn line(pool: &PgPool, id: Uuid) -> sqlx::Result<Option<String>> {
    let Some(alert) = alerts::find(pool, id).await? else {
        return Ok(None);
    };
    let all = RangeFilter::default();
    let exported = ExportedAlert {
        alert,
        related_flows: alerts::flows_of(pool, id, &all, i64::MAX, 0).await?,
        events: triage::events_of(pool, id, &all, i64::MAX, 0).await?,
    };
    let mut line = serde_json::to_string(&exported).expect("una alerta siempre se puede escribir");
    line.push('\n');
    Ok(Some(line))
}
