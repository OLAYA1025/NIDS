//! Ayudas para los tests de la API.

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use nids_backend::api;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

/// Pide `path` a la API. Si la respuesta no es JSON, el cuerpo sale `Null`.
pub async fn get(pool: &PgPool, path: &str) -> (StatusCode, Value) {
    let request = Request::get(path).body(Body::empty()).unwrap();
    let response = api::router(pool.clone()).oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}
