mod common;

use axum::Router;
use axum::http::{StatusCode, header};
use common::{Reply, send};
use nids_backend::api;
use nids_backend::auth::{self, AccountError};
use nids_backend::events::AlertEvents;
use serde_json::json;
use sqlx::PgPool;

const PASSWORD: &str = "una clave de prueba";

async fn app_with_account(pool: &PgPool) -> Router {
    auth::create_user(pool, "ana", PASSWORD, false)
        .await
        .unwrap();
    api::router(
        pool.clone(),
        AlertEvents::default(),
        common::lan(),
        Default::default(),
    )
}

async fn login(app: &Router, username: &str, password: &str) -> Reply {
    let body = json!({"username": username, "password": password});
    send(app, "POST", "/api/v1/auth/login", None, Some(body)).await
}

/// La parte de la cookie que devuelve el navegador.
async fn sign_in(app: &Router) -> String {
    let reply = login(app, "ana", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let cookie = reply.headers[header::SET_COOKIE].to_str().unwrap();
    cookie.split(';').next().unwrap().into()
}

async fn me(app: &Router, cookie: &str) -> Reply {
    send(app, "GET", "/api/v1/auth/me", Some(cookie), None).await
}

#[sqlx::test]
async fn everything_but_login_health_and_docs_needs_a_session(pool: PgPool) {
    let app = app_with_account(&pool).await;
    let id = "d8ae93fb-d978-473a-9563-d56dc887417c";
    for (method, path) in [
        ("GET", "/alerts".to_string()),
        ("GET", format!("/alerts/{id}")),
        ("GET", format!("/alerts/{id}/flows")),
        // Ni siquiera dice si los parámetros están bien.
        ("GET", "/alerts?page=0".into()),
        ("GET", format!("/alerts/{id}/events")),
        ("PATCH", format!("/alerts/{id}")),
        ("POST", format!("/alerts/{id}/notes")),
        ("GET", "/stream".into()),
        ("GET", "/overview".into()),
        ("GET", "/devices".into()),
        ("GET", "/alerts/export".into()),
        ("GET", "/destinations/countries".into()),
        ("GET", "/destinations/asns".into()),
        ("GET", "/destinations/domains".into()),
        ("GET", "/devices/02:00:00:00:00:20".into()),
        ("GET", "/devices/02:00:00:00:00:20/traffic".into()),
        ("GET", "/devices/02:00:00:00:00:20/conversations".into()),
        ("GET", "/devices/02:00:00:00:00:20/domains".into()),
        ("GET", "/devices/02:00:00:00:00:20/alerts".into()),
        ("GET", "/traffic/series".into()),
        ("GET", "/traffic/top-hosts".into()),
        ("GET", "/traffic/top-conversations".into()),
        ("GET", "/auth/me".into()),
        ("POST", "/auth/logout".into()),
    ] {
        for cookie in [None, Some("nids_session=inventada"), Some("otra=1")] {
            let reply = send(&app, method, &format!("/api/v1{path}"), cookie, None).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(reply.body["error"]["code"], "unauthenticated", "{path}");
        }
    }
    let health = send(&app, "GET", "/api/v1/health", None, None).await;
    assert_eq!(health.status, StatusCode::OK);
}

#[sqlx::test]
async fn login_opens_a_session(pool: PgPool) {
    let app = app_with_account(&pool).await;

    let reply = login(&app, "ana", PASSWORD).await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body, json!({"username": "ana"}));
    let cookie = reply.headers[header::SET_COOKIE].to_str().unwrap();
    for part in ["HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(cookie.contains(part), "{cookie}");
    }

    let session = cookie.split(';').next().unwrap();
    // El navegador puede mandar más cookies del mismo sitio.
    let reply = me(&app, &format!("otra=1; {session}; mas=2")).await;
    assert_eq!(reply.body, json!({"username": "ana"}));
    let alerts = send(&app, "GET", "/api/v1/alerts", Some(session), None).await;
    assert_eq!(alerts.status, StatusCode::OK);
}

#[sqlx::test]
async fn the_database_never_holds_the_secrets(pool: PgPool) {
    let app = app_with_account(&pool).await;
    let cookie = sign_in(&app).await;
    let token = cookie.strip_prefix("nids_session=").unwrap();
    assert_eq!(token.len(), 64, "32 bytes al azar en hexadecimal");

    let (hash, stored_token): (String, Vec<u8>) =
        sqlx::query_as("SELECT password_hash, token_hash FROM app_user, session")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(hash.starts_with("$argon2id$"), "{hash}");
    assert_ne!(stored_token, token.as_bytes());
}

#[sqlx::test]
async fn wrong_credentials_all_look_the_same(pool: PgPool) {
    let app = app_with_account(&pool).await;

    let wrong_password = login(&app, "ana", "otra clave cualquiera").await;
    let wrong_user = login(&app, "eva", PASSWORD).await;

    assert_eq!(wrong_password.status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong_password.body["error"]["code"], "invalid_credentials");
    assert!(!wrong_password.headers.contains_key(header::SET_COOKIE));
    assert_eq!(wrong_user.status, wrong_password.status);
    assert_eq!(wrong_user.body, wrong_password.body);
}

#[sqlx::test]
async fn nobody_gets_in_before_the_account_exists(pool: PgPool) {
    let reply = login(
        &api::router(
            pool,
            AlertEvents::default(),
            common::lan(),
            Default::default(),
        ),
        "",
        "",
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn login_needs_both_fields_as_json(pool: PgPool) {
    let app = app_with_account(&pool).await;
    let path = "/api/v1/auth/login";

    let incomplete = send(&app, "POST", path, None, Some(json!({"username": "ana"}))).await;
    assert_eq!(incomplete.status, StatusCode::BAD_REQUEST);
    assert_eq!(incomplete.body["error"]["code"], "invalid_request");
    let empty = send(&app, "POST", path, None, None).await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn five_failures_in_a_row_close_the_door(pool: PgPool) {
    let app = app_with_account(&pool).await;
    for _ in 0..4 {
        login(&app, "ana", "mala").await;
    }
    // Un acierto pone la cuenta a cero.
    let cookie = sign_in(&app).await;
    for _ in 0..5 {
        let reply = login(&app, "ana", "mala").await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    let blocked = login(&app, "ana", PASSWORD).await;

    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(blocked.body["error"]["code"], "too_many_attempts");
    let wait: u64 = blocked.headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((890..=900).contains(&wait), "{wait}");
    // Quien ya estaba dentro sigue dentro.
    assert_eq!(me(&app, &cookie).await.status, StatusCode::OK);
}

#[sqlx::test]
async fn many_attempts_at_once_do_not_dodge_the_limit(pool: PgPool) {
    let app = app_with_account(&pool).await;

    let attempts: Vec<_> = (0..12)
        .map(|_| {
            let app = app.clone();
            tokio::spawn(async move { login(&app, "ana", "mala").await.status })
        })
        .collect();
    let mut tried = 0;
    for attempt in attempts {
        if attempt.await.unwrap() == StatusCode::UNAUTHORIZED {
            tried += 1;
        }
    }

    assert_eq!(tried, 5);
}

#[sqlx::test]
async fn logout_ends_only_that_session(pool: PgPool) {
    let app = app_with_account(&pool).await;
    let (first, second) = (sign_in(&app).await, sign_in(&app).await);

    let reply = send(&app, "POST", "/api/v1/auth/logout", Some(&first), None).await;

    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let cleared = reply.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cleared.starts_with("nids_session=;"), "{cleared}");
    assert!(cleared.contains("Max-Age=0"), "{cleared}");
    assert_eq!(me(&app, &first).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(me(&app, &second).await.status, StatusCode::OK);
}

#[sqlx::test]
async fn sessions_expire_unless_they_are_used(pool: PgPool) {
    let app = app_with_account(&pool).await;
    let cookie = sign_in(&app).await;
    let set_expiry = async |interval: &str| {
        sqlx::query("UPDATE session SET expires_at = now() + $1::text::interval")
            .bind(interval)
            .execute(&pool)
            .await
            .unwrap();
    };

    set_expiry("1 minute").await;
    assert_eq!(me(&app, &cookie).await.status, StatusCode::OK);
    let renewed: bool =
        sqlx::query_scalar("SELECT expires_at > now() + interval '11 hours' FROM session")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(renewed);

    set_expiry("-1 second").await;
    assert_eq!(me(&app, &cookie).await.status, StatusCode::UNAUTHORIZED);
    // Las caducadas se limpian al volver a entrar.
    sign_in(&app).await;
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM session")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sessions, 1);
}

#[sqlx::test]
async fn there_is_a_single_account(pool: PgPool) {
    let app = app_with_account(&pool).await;

    for username in ["ana", "eva"] {
        let again = auth::create_user(&pool, username, "otra clave de prueba", false).await;
        assert!(matches!(again, Err(AccountError::Exists(name)) if name == "ana"));
    }

    assert_eq!(login(&app, "ana", PASSWORD).await.status, StatusCode::OK);
}

#[sqlx::test]
async fn reset_changes_the_password_and_closes_sessions(pool: PgPool) {
    let app = app_with_account(&pool).await;
    let cookie = sign_in(&app).await;

    // No vale para otro nombre: no hay una segunda cuenta que reiniciar.
    let other = auth::create_user(&pool, "eva", "otra clave de prueba", true).await;
    assert!(matches!(other, Err(AccountError::Exists(_))));
    auth::create_user(&pool, "ana", "otra clave de prueba", true)
        .await
        .unwrap();

    assert_eq!(me(&app, &cookie).await.status, StatusCode::UNAUTHORIZED);
    let old = login(&app, "ana", PASSWORD).await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let new = login(&app, "ana", "otra clave de prueba").await;
    assert_eq!(new.status, StatusCode::OK);
}

#[sqlx::test]
async fn weak_accounts_are_rejected(pool: PgPool) {
    // 11 letras, aunque con las tildes pasen de 12 bytes.
    let short = auth::create_user(&pool, "ana", "ñandúñandúñ", false).await;
    assert!(matches!(short, Err(AccountError::ShortPassword)));
    let unnamed = auth::create_user(&pool, "  ", PASSWORD, false).await;
    assert!(matches!(unnamed, Err(AccountError::EmptyUsername)));
}
