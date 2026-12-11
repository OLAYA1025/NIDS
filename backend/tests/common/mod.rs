//! Ayudas para los tests de la API.
#![allow(dead_code)] // Cada fichero de tests usa solo algunas.

pub mod mmdb;

use std::sync::LazyLock;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use chrono::{DateTime, DurationRound, SecondsFormat, TimeDelta, Utc};
use nids_backend::api;
use nids_backend::events::AlertEvents;
use serde_json::{Value, json};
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
        &api::router(
            pool.clone(),
            AlertEvents::default(),
            lan(),
            Default::default(),
        ),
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
        &api::router(
            pool.clone(),
            AlertEvents::default(),
            lan(),
            Default::default(),
        ),
        "GET",
        path,
        cookie,
        None,
    )
    .await;
    (reply.status, reply.body)
}

pub const ROUTER: &str = "192.168.50.1";
pub const PHONE: &str = "192.168.50.20";
pub const LAPTOP: &str = "192.168.50.30";
pub const WEB: &str = "203.0.113.10";

pub fn iso(ts: DateTime<Utc>) -> String {
    ts.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Una hora en punto reciente: los datos viejos no se cargan.
pub fn base() -> DateTime<Utc> {
    // Una sola vez, por si el test cruza una hora en punto.
    static BASE: LazyLock<DateTime<Utc>> = LazyLock::new(|| {
        let this_hour = Utc::now().duration_trunc(TimeDelta::hours(1)).unwrap();
        this_hour - TimeDelta::hours(3)
    });
    *BASE
}

/// Un flujo de `src` a `dst`, con los segundos contados desde `base`.
pub fn flow(src: &str, dst: &str, seconds: (i64, i64), bytes: (i64, i64)) -> Value {
    let at = |seconds| iso(base() + TimeDelta::seconds(seconds));
    json!({
        "flow_id": uuid::Uuid::from_u128(rand_id()),
        "first_ts": at(seconds.0), "last_ts": at(seconds.1),
        "src_ip": src, "src_port": 40000, "src_mac": "02:00:00:00:00:20",
        "dst_ip": dst, "dst_port": 443, "dst_mac": "02:00:00:00:00:01",
        "protocol": 6, "ip_version": if src.contains(':') { 6 } else { 4 },
        "src2dst_bytes": bytes.0, "dst2src_bytes": bytes.1,
        "src2dst_packets": 3, "dst2src_packets": 6,
        "in_scope": true, "expiration": "inactividad"
    })
}

/// Un id distinto en cada llamada, con forma de UUID v4.
fn rand_id() -> u128 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    0x4000_8000_0000_0000_0000 | u128::from(NEXT.fetch_add(1, Ordering::Relaxed))
}
