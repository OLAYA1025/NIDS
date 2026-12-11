//! `GET /health`: estado del backend, de la base de datos y de la ingesta.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;

/// Ficheros del contrato que se ingieren. `alerts.lowconf.jsonl` se ignora en esta fase.
const INGESTED_FILES: [&str; 5] = [
    "alerts.jsonl",
    "alerts.flows.jsonl",
    "traffic.flows.jsonl",
    "dns.jsonl",
    "leases.jsonl",
];

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    Ok,
    Error,
}

#[derive(Serialize, ToSchema)]
pub struct Health {
    status: HealthStatus,
    database: HealthStatus,
    ingest: Vec<FileProgress>,
}

#[derive(Serialize, ToSchema)]
pub struct FileProgress {
    file: String,
    /// Hora del dato más reciente leído; `null` si aún no se ha leído nada.
    #[serde(serialize_with = "super::time::option")]
    #[schema(required = true)]
    last_data_ts: Option<DateTime<Utc>>,
    /// Cuándo se leyó.
    #[serde(serialize_with = "super::time::option")]
    #[schema(required = true)]
    last_read_at: Option<DateTime<Utc>>,
}

/// Estado del backend, de la base de datos y de la ingesta
///
/// Responde 200 también si la base de datos falla: el fallo va en el cuerpo.
#[utoipa::path(get, path = "/health", operation_id = "get_health", tag = "estado", responses((status = 200, body = Health)))]
pub async fn health(State(pool): State<PgPool>) -> Json<Health> {
    Json(match ingest_progress(&pool).await {
        Ok(ingest) => Health {
            status: HealthStatus::Ok,
            database: HealthStatus::Ok,
            ingest,
        },
        Err(error) => {
            tracing::error!(%error, "la base de datos no responde");
            Health {
                status: HealthStatus::Error,
                database: HealthStatus::Error,
                ingest: Vec::new(),
            }
        }
    })
}

/// Una entrada por fichero, en orden fijo, aunque todavía no se haya leído.
async fn ingest_progress(pool: &PgPool) -> Result<Vec<FileProgress>, sqlx::Error> {
    let rows = sqlx::query!("SELECT file, last_data_ts, last_read_at FROM ingest_offset")
        .fetch_all(pool)
        .await?;
    Ok(INGESTED_FILES
        .iter()
        .map(|file| {
            let row = rows.iter().find(|row| row.file == *file);
            FileProgress {
                file: file.to_string(),
                last_data_ts: row.and_then(|row| row.last_data_ts),
                last_read_at: row.map(|row| row.last_read_at),
            }
        })
        .collect())
}
