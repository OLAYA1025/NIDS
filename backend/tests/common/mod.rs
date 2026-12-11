//! Ayudas para los tests de la API.
#![allow(dead_code)] // Cada fichero de tests usa solo algunas.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use nids_backend::api;
use nids_backend::events::AlertEvents;
use serde_json::Value;
use sqlx::PgPool;
use sqlx::types::ipnet::IpNet;
use tower::ServiceExt;

pub fn lan() -> IpNet {
    "192.168.50.0/24".parse().unwrap()
}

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
    let reply = send(
        &api::router(pool.clone(), AlertEvents::default(), lan()),
        "GET",
        path,
        None,
        None,
    )
    .await;
    (reply.status, reply.body)
}

pub const COOKIE: &str = "nids_session=prueba";

/// Abre a mano la sesión de `COOKIE`, sin pasar por el login.
pub async fn sign_in(pool: &PgPool) {
    sqlx::raw_sql(
        "INSERT INTO app_user (username, password_hash) VALUES ('ana', '-')
         ON CONFLICT DO NOTHING;
         INSERT INTO session (token_hash, expires_at)
         VALUES (sha256('prueba'), now() + interval '12 hours') ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await
    .unwrap();
}

/// Pide `path` con sesión.
pub async fn get(pool: &PgPool, path: &str) -> (StatusCode, Value) {
    sign_in(pool).await;
    let cookie = Some(COOKIE);
    let reply = send(
        &api::router(pool.clone(), AlertEvents::default(), lan()),
        "GET",
        path,
        cookie,
        None,
    )
    .await;
    (reply.status, reply.body)
}
