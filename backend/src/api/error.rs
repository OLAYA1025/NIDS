//! Errores de la API, siempre como `{"error": {"code", "message"}}`.

use std::time::Duration;

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::ToSchema;

pub enum ApiError {
    /// La petición está mal; el texto explica por qué.
    Invalid(String),
    /// Falta la sesión o ha caducado.
    Unauthenticated,
    InvalidCredentials,
    /// Cuánto hay que esperar para volver a intentarlo.
    TooManyAttempts(Duration),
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
    /// Para el programa: `invalid_request`, `unauthenticated`, `invalid_credentials`,
    /// `too_many_attempts`, `not_found`, `method_not_allowed` o `internal_error`.
    #[schema(example = "not_found")]
    code: &'static str,
    /// Para la persona.
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, "invalid_request", message),
            Self::Unauthenticated => (
                StatusCode::UNAUTHORIZED,
                "unauthenticated",
                "hay que iniciar sesión".into(),
            ),
            Self::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "invalid_credentials",
                "usuario o contraseña incorrectos".into(),
            ),
            Self::TooManyAttempts(wait) => {
                let seconds = wait.as_secs_f64().ceil() as u64;
                let message = format!(
                    "demasiados intentos fallidos; prueba dentro de {} min",
                    seconds.div_ceil(60)
                );
                let code = "too_many_attempts";
                let error = ErrorDetail { code, message };
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    [(header::RETRY_AFTER, seconds.to_string())],
                    Json(ErrorBody { error }),
                )
                    .into_response();
            }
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

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self::Invalid(format!("cuerpo no válido: {}", rejection.body_text()))
    }
}

impl From<PathRejection> for ApiError {
    fn from(rejection: PathRejection) -> Self {
        Self::Invalid(format!("ruta no válida: {}", rejection.body_text()))
    }
}
