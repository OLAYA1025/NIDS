//! `GET /health`: estado del backend, de la base de datos y de la ingesta.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use nids_domain::health::{FileHealth, HealthReport, ServiceStatus};
use serde::Serialize;
use utoipa::ToSchema;

use crate::AppState;
use crate::dto::iso_ms;

/// Respuesta de `GET /api/v1/health`.
#[derive(Debug, Serialize, ToSchema)]
pub struct HealthDto {
    /// `"ok"` o `"degradado"` (la base de datos no responde o no llegan datos).
    #[schema(example = "ok")]
    pub status: &'static str,
    /// `"ok"` o `"error"`.
    #[schema(example = "ok")]
    pub database: &'static str,
    /// `true` si algún fichero ha tenido líneas en los últimos 5 minutos.
    pub data_flowing: bool,
    pub files: Vec<FileHealthDto>,
}

/// Progreso de la ingesta de un fichero del contrato.
#[derive(Debug, Serialize, ToSchema)]
pub struct FileHealthDto {
    #[schema(example = "alerts.jsonl")]
    pub file: String,
    /// Hora (ISO 8601, UTC) a la que se leyó la última línea, o `null`.
    pub last_line_at: Option<String>,
    /// `true` si lleva 5 minutos o más sin líneas nuevas.
    pub stale: bool,
}

// `From` es el trait estándar para convertir un tipo en otro. Con él,
// `HealthDto::from(report)` (o `report.into()`) hace la conversión.
impl From<HealthReport> for HealthDto {
    fn from(r: HealthReport) -> Self {
        Self {
            status: match r.status {
                ServiceStatus::Ok => "ok",
                ServiceStatus::Degraded => "degradado",
            },
            database: if r.database_ok { "ok" } else { "error" },
            data_flowing: r.data_flowing,
            files: r.files.into_iter().map(FileHealthDto::from).collect(),
        }
    }
}

impl From<FileHealth> for FileHealthDto {
    fn from(f: FileHealth) -> Self {
        Self {
            file: f.file,
            last_line_at: f.last_line_at.map(iso_ms),
            stale: f.stale,
        }
    }
}

/// Estado del backend. No exige sesión.
///
/// Devuelve 200 si la base de datos responde (aunque no lleguen datos; eso lo
/// dice el cuerpo) y 503 si no responde, para que un monitor externo lo note.
#[utoipa::path(
    get,
    path = "/api/v1/health",
    tag = "sistema",
    responses(
        (status = 200, body = HealthDto, description = "La base de datos responde"),
        (status = 503, body = HealthDto, description = "La base de datos no responde"),
    )
)]
pub async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let report = state.health.check().await;
    let code = if report.database_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(HealthDto::from(report)))
}
