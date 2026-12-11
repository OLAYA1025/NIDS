//! Ayudas para los tests de la API.
#![allow(dead_code)] // Cada fichero de tests usa solo algunas.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use nids_backend::api;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// `Null` si la respuesta no es JSON.
    pub body: Value,
}

pub async fn send(
    app: &Router,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    json: Option<Value>,
) -> Reply {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let body = match json {
        Some(json) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(json.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    }
}

/// Pide `path` sin sesión.
pub async fn get_anonymous(pool: &PgPool, path: &str) -> (StatusCode, Value) {
    let reply = send(&api::router(pool.clone()), "GET", path, None, None).await;
    (reply.status, reply.body)
}

/// Pide `path` con una sesión puesta a mano en la base, sin pasar por el login.
pub async fn get(pool: &PgPool, path: &str) -> (StatusCode, Value) {
    sqlx::raw_sql(
        "INSERT INTO app_user (username, password_hash) VALUES ('ana', '-')
         ON CONFLICT DO NOTHING;
         INSERT INTO session (token_hash, expires_at)
         VALUES (sha256('prueba'), now() + interval '12 hours') ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await
    .unwrap();
    let cookie = Some("nids_session=prueba");
    let reply = send(&api::router(pool.clone()), "GET", path, cookie, None).await;
    (reply.status, reply.body)
}
