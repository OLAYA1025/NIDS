//! Errores de la API: todos se devuelven como JSON `{"error": "..."}`.

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use nids_application::AppError;
use serde::Serialize;
use utoipa::ToSchema;

/// Cuerpo de cualquier respuesta de error.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorDto {
    /// Explicación en español, pensada para mostrarla tal cual.
    pub error: String,
}

/// Un error listo para enviarse: código HTTP + mensaje.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl ApiError {
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorDto {
                error: self.message,
            }),
        )
            .into_response()
    }
}

impl From<AppError> for ApiError {
    fn from(e: AppError) -> Self {
        match e {
            AppError::Invalid(msg) => Self::bad_request(msg),
            AppError::NotFound(_) => Self {
                status: StatusCode::NOT_FOUND,
                message: e.to_string(),
            },
            AppError::Unauthorized => Self {
                status: StatusCode::UNAUTHORIZED,
                message: "hace falta iniciar sesión".into(),
            },
            AppError::Port(inner) => {
                // El detalle (puede incluir SQL) va al log, no al navegador.
                tracing::error!("error interno: {inner}");
                Self {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    message: "error interno del servidor".into(),
                }
            }
        }
    }
}

// Los errores de Axum al leer la petición (query, ruta o cuerpo mal
// formados) también salen como JSON, con su explicación.
impl From<QueryRejection> for ApiError {
    fn from(e: QueryRejection) -> Self {
        Self::bad_request(format!("parámetros no válidos: {}", e.body_text()))
    }
}

impl From<PathRejection> for ApiError {
    fn from(e: PathRejection) -> Self {
        Self::bad_request(format!("ruta no válida: {}", e.body_text()))
    }
}

impl From<JsonRejection> for ApiError {
    fn from(e: JsonRejection) -> Self {
        Self::bad_request(format!("cuerpo JSON no válido: {}", e.body_text()))
    }
}
