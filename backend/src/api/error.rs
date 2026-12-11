//! Errores de la API, siempre como `{"error": {"code", "message"}}`.

use axum::Json;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

pub enum ApiError {
    /// La petición está mal; el texto explica por qué.
    Invalid(String),
    NotFound,
    MethodNotAllowed,
    Database(sqlx::Error),
}

#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Serialize, ToSchema)]
struct ErrorDetail {
    /// Para el programa: `invalid_request`, `not_found`, `method_not_allowed` o `internal_error`.
    #[schema(example = "not_found")]
    code: &'static str,
    /// Para la persona.
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, "invalid_request", message),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found", "no existe".into()),
            Self::MethodNotAllowed => (
                StatusCode::METHOD_NOT_ALLOWED,
                "method_not_allowed",
                "esta ruta no admite ese método".into(),
            ),
            Self::Database(error) => {
                // El detalle va al log: puede nombrar tablas o valores.
                tracing::error!(%error, "fallo de la base de datos");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "error interno del backend".into(),
                )
            }
        };
        let error = ErrorDetail { code, message };
        (status, Json(ErrorBody { error })).into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::Invalid(format!("parámetros no válidos: {}", rejection.body_text()))
    }
}

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        Self::Invalid(format!("ruta no válida: {}", rejection.body_text()))
    }
}
