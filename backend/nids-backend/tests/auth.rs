//! Autenticación de punta a punta (argon2 y sesiones reales en PostgreSQL).
//! Es uno de los tests mínimos de la guía: una ruta protegida sin sesión
//! devuelve 401.

mod common;

use axum::body::Body;
use axum::http::header::COOKIE;
use axum::http::{Request, StatusCode};
use sqlx::PgPool;

use common::{PASSWORD, TestApp};

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn protected_route_without_session_is_401(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (status, body) = app.get_anonymous("/api/v1/alerts").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].is_string());
    // `/health` no exige sesión.
    let (status, _) = app.get_anonymous("/api/v1/health").await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn login_gives_a_session_that_works(pool: PgPool) {
    let app = TestApp::new(pool).await;
    let (status, body) = app.get("/api/v1/auth/me").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["username"], "admin");
    let (status, _) = app.get("/api/v1/alerts").await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn wrong_password_gets_no_session(pool: PgPool) {
    let app = TestApp::new(pool).await;
    assert!(app.login("contraseña equivocada").await.is_none());
    assert!(app.login(PASSWORD).await.is_some());
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn logout_ends_the_session(pool: PgPool) {
    let app = TestApp::new(pool.clone()).await;
    let request = Request::post("/api/v1/auth/logout")
        .header(COOKIE, &app.cookie)
        .body(Body::empty())
        .unwrap_or_default();
    let (status, _) = app.send(request).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.get("/api/v1/auth/me").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "nids_adapter_postgres::MIGRATOR")]
#[ignore = "necesita PostgreSQL (docker compose up -d)"]
async fn the_database_never_stores_secrets_in_clear(pool: PgPool) {
    let app = TestApp::new(pool.clone()).await;
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM app_user")
        .fetch_one(&pool)
        .await
        .unwrap_or_default();
    assert!(hash.starts_with("$argon2id$"));
    assert!(!hash.contains(PASSWORD));
    let token = app.cookie.trim_start_matches("nids_session=");
    let stored: Vec<String> = sqlx::query_scalar("SELECT token_digest FROM session")
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
    assert_eq!(stored.len(), 1);
    assert_ne!(
        stored[0], token,
        "en la base de datos va la huella, no el token"
    );
}
