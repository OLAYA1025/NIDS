//! Adaptador HTTP (Axum): traduce peticiones HTTP a casos de uso y su
//! resultado a JSON.
//!
//! Los tipos que se envían como JSON (`*Dto`) viven aquí y no en el dominio,
//! para que el dominio no dependa de `serde` ni del formato de la API.

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, SecondsFormat, Utc};
use nids_application::health::HealthQuery;
use nids_domain::health::{FileHealth, HealthReport, ServiceStatus};
use serde::Serialize;

/// Estado compartido por todos los handlers: los casos de uso que necesitan.
///
/// Axum clona el estado en cada petición; por eso guarda `Arc`s (clonar un
/// `Arc` solo copia un puntero).
#[derive(Clone)]
pub struct AppState {
    pub health: Arc<dyn HealthQuery>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState").finish_non_exhaustive()
    }
}

/// Todas las rutas de la API, bajo el prefijo `/api/v1`.
pub fn router(state: AppState) -> Router {
    let api = Router::new().route("/health", get(health));
    Router::new().nest("/api/v1", api).with_state(state)
}

/// Respuesta de `GET /api/v1/health`.
#[derive(Debug, Serialize)]
struct HealthDto {
    /// `"ok"` o `"degradado"`.
    status: &'static str,
    /// `"ok"` o `"error"`.
    database: &'static str,
    data_flowing: bool,
    files: Vec<FileHealthDto>,
}

#[derive(Debug, Serialize)]
struct FileHealthDto {
    file: String,
    /// Hora de la última línea ingerida, ISO 8601 en UTC con milisegundos.
    last_line_at: Option<String>,
    stale: bool,
}

/// Formato de horas del contrato: `2026-12-10T12:00:00.000Z`.
fn iso_ms(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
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

/// `GET /api/v1/health`. No exige sesión (según el diseño).
///
/// Devuelve 200 si la base de datos responde (aunque no lleguen datos; eso lo
/// dice el cuerpo) y 503 si no responde, para que un monitor externo lo note.
async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let report = state.health.check().await;
    let code = if report.database_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(HealthDto::from(report)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use axum::body::Body;
    use axum::http::Request;
    use chrono::TimeZone;
    use http_body_util::BodyExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    /// Caso de uso falso: devuelve siempre el mismo informe.
    struct FixedHealth(HealthReport);

    #[async_trait]
    impl HealthQuery for FixedHealth {
        async fn check(&self) -> HealthReport {
            self.0.clone()
        }
    }

    /// Hace una petición al router sin abrir ningún puerto de red.
    async fn get_json(report: HealthReport, uri: &str) -> (StatusCode, Value) {
        let app = router(AppState {
            health: Arc::new(FixedHealth(report)),
        });
        let request = Request::get(uri).body(Body::empty()).unwrap_or_default();
        // `oneshot` envía una sola petición al router, como si llegara por red.
        let response = match app.oneshot(request).await {
            Ok(r) => r,
            Err(never) => match never {},
        };
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .map(|b| b.to_bytes())
            .unwrap_or_default();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body)
    }

    fn report(database_ok: bool) -> HealthReport {
        let t = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).single();
        HealthReport {
            status: if database_ok {
                ServiceStatus::Ok
            } else {
                ServiceStatus::Degraded
            },
            database_ok,
            data_flowing: database_ok,
            files: vec![FileHealth {
                file: "alerts.jsonl".into(),
                last_line_at: t,
                stale: false,
            }],
        }
    }

    #[tokio::test]
    async fn health_ok_returns_200_and_contract_time_format() {
        let (status, body) = get_json(report(true), "/api/v1/health").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body,
            json!({
                "status": "ok",
                "database": "ok",
                "data_flowing": true,
                "files": [{"file": "alerts.jsonl", "last_line_at": "2026-12-10T12:00:00.000Z", "stale": false}]
            })
        );
    }

    #[tokio::test]
    async fn health_with_database_down_returns_503() {
        let (status, body) = get_json(report(false), "/api/v1/health").await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "degradado");
        assert_eq!(body["database"], "error");
    }

    #[tokio::test]
    async fn unknown_route_is_404() {
        let (status, _) = get_json(report(true), "/api/v1/nope").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
