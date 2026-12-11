//! `GET /health`: estado del backend, de la base de datos y de la ingesta.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;

/// Ficheros del contrato que se ingieren. `alerts.lowconf.jsonl` se ignora en esta fase.
const INGESTED_FILES: [&str; 5] = [
    "alerts.jsonl",
    "alerts.flows.jsonl",
    "traffic.flows.jsonl",
    "dns.jsonl",
    "leases.jsonl",
];

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Ok,
    Error,
}

#[derive(Serialize)]
pub struct Health {
    status: Status,
    database: Status,
    ingest: Vec<FileProgress>,
}

#[derive(Serialize)]
struct FileProgress {
    file: String,
    /// Hora del dato más reciente leído; `null` si aún no se ha leído nada.
    #[serde(serialize_with = "super::time::option")]
    last_data_ts: Option<DateTime<Utc>>,
    /// Cuándo se leyó.
    #[serde(serialize_with = "super::time::option")]
    last_read_at: Option<DateTime<Utc>>,
}

/// Responde 200 también si la base de datos falla: el fallo va en el cuerpo.
pub async fn health(State(pool): State<PgPool>) -> Json<Health> {
    Json(match ingest_progress(&pool).await {
        Ok(ingest) => Health {
            status: Status::Ok,
            database: Status::Ok,
            ingest,
        },
        Err(error) => {
            tracing::error!(%error, "la base de datos no responde");
            Health {
                status: Status::Error,
                database: Status::Error,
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
