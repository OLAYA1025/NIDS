//! `/auth`: entrar, salir y saber quién ha entrado. También el control de sesión
//! de las rutas protegidas.

use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use axum::{Extension, Json};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tokio::sync::Mutex;
use utoipa::ToSchema;

use super::error::{ApiError, ErrorBody};
use super::params;
use crate::auth::{self, LoginThrottle};

pub const COOKIE: &str = "nids_session";

/// Sin `Secure`: el panel va por HTTP dentro del propio equipo. Sin `Max-Age`: la
/// caducidad la lleva el servidor, que la renueva con el uso.
const COOKIE_ATTRIBUTES: &str = "HttpOnly; SameSite=Strict; Path=/";

/// Lo que deja `require_session` para las rutas protegidas.
#[derive(Clone)]
pub struct Session {
    username: String,
    token: String,
}

#[derive(Deserialize, ToSchema)]
pub struct Credentials {
    username: String,
    #[schema(format = Password)]
    password: String,
}

#[derive(Serialize, ToSchema)]
pub struct CurrentUser {
    username: String,
}

impl Session {
    pub fn username(&self) -> &str {
        &self.username
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

/// Entrar
///
/// La sesión va en una cookie que el navegador guarda y envía solo.
#[utoipa::path(
    post,
    path = "/auth/login",
    operation_id = "login",
    tag = "sesión",
    request_body = Credentials,
    responses(
        (status = 200, body = CurrentUser),
        (status = 400, body = ErrorBody),
        (status = 401, body = ErrorBody, description = "Usuario o contraseña incorrectos"),
        (status = 429, body = ErrorBody, description = "Demasiados fallos; `Retry-After` dice los segundos de espera")
    )
)]
pub async fn login(
    State(pool): State<PgPool>,
    State(throttle): State<Arc<Mutex<LoginThrottle>>>,
    params::Json(credentials): params::Json<Credentials>,
) -> Result<([(HeaderName, String); 1], Json<CurrentUser>), ApiError> {
    // Se retiene hasta saber el resultado: los intentos van de uno en uno, y
    // lanzar muchos a la vez no esquiva el límite.
    let mut throttle = throttle.lock().await;
    throttle
        .check(Instant::now())
        .map_err(ApiError::TooManyAttempts)?;
    let Credentials { username, password } = credentials;
    if !auth::credentials_are_valid(&pool, &username, password).await? {
        throttle.failed(Instant::now());
        // Sin el nombre: es fácil escribir ahí la contraseña por error.
        tracing::warn!("intento de entrada fallido");
        return Err(ApiError::InvalidCredentials);
    }
    throttle.succeeded();
    drop(throttle);

    let token = auth::open_session(&pool).await?;
    let cookie = format!("{COOKIE}={token}; {COOKIE_ATTRIBUTES}");
    let username = username.trim().to_owned();
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(CurrentUser { username }),
    ))
}

/// Salir
#[utoipa::path(
    post,
    path = "/auth/logout",
    operation_id = "logout",
    tag = "sesión",
    responses((status = 204, description = "Sesión cerrada"))
)]
pub async fn logout(
    State(pool): State<PgPool>,
    Extension(session): Extension<Session>,
) -> Result<(StatusCode, [(HeaderName, String); 1]), ApiError> {
    auth::close_session(&pool, &session.token).await?;
    let cookie = format!("{COOKIE}=; Max-Age=0; {COOKIE_ATTRIBUTES}");
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]))
}

/// Quién ha entrado
#[utoipa::path(
    get,
    path = "/auth/me",
    operation_id = "get_current_user",
    tag = "sesión",
    responses((status = 200, body = CurrentUser))
)]
pub async fn me(Extension(session): Extension<Session>) -> Json<CurrentUser> {
    Json(CurrentUser {
        username: session.username,
    })
}

/// Corta con 401 las peticiones sin una sesión vigente.
pub async fn require_session(
    State(pool): State<PgPool>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = session_token(request.headers()).ok_or(ApiError::Unauthenticated)?;
    let username = auth::session_user(&pool, &token)
        .await?
        .ok_or(ApiError::Unauthenticated)?;
    request.extensions_mut().insert(Session { username, token });
    Ok(next.run(request).await)
}

fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, token)| token.to_owned())
}
