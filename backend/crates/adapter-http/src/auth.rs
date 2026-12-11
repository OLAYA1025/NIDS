//! Sesión por cookie: `POST /auth/login`, `POST /auth/logout`, `GET /auth/me`
//! y el *middleware* que exige sesión en el resto de rutas.
//!
//! Un *middleware* es código que se ejecuta antes del handler de cada ruta.
//! Aquí lee la cookie, busca la sesión y, si no vale, corta con 401 sin
//! llegar a ejecutar el handler.

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Request, State};
use axum::http::header::{COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use nids_application::AppError;
use nids_domain::auth::{SESSION_TTL, User};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::AppState;
use crate::error::{ApiError, ErrorDto};

/// Nombre de la cookie de sesión.
pub const SESSION_COOKIE: &str = "nids_session";

/// Usuario de la petición en curso. El middleware lo deja en las
/// "extensiones" de la petición y los handlers lo leen con
/// `Extension<CurrentUser>`.
#[derive(Debug, Clone)]
pub struct CurrentUser(pub User);

#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginDto {
    #[schema(example = "admin")]
    pub username: String,
    pub password: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MeDto {
    #[schema(example = "admin")]
    pub username: String,
}

/// Valor del token en la cabecera `Cookie`, si viene.
pub fn session_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value.to_owned())
        .filter(|v| !v.is_empty())
}

/// Cookie de sesión:
/// - `HttpOnly`: el JavaScript de la página no puede leerla.
/// - `SameSite=Strict`: el navegador no la envía desde otras webs (evita que
///   otra página haga peticiones en tu nombre).
/// - `Path=/api`: solo viaja a la API.
fn session_cookie(value: &str, max_age_secs: i64) -> HeaderValue {
    let cookie = format!(
        "{SESSION_COOKIE}={value}; HttpOnly; SameSite=Strict; Path=/api; Max-Age={max_age_secs}"
    );
    HeaderValue::from_str(&cookie).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// Middleware: deja pasar solo peticiones con una sesión válida.
pub async fn require_session(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = session_token(request.headers()).ok_or(AppError::Unauthorized)?;
    let user = state.auth.current_user(&token).await?;
    request.extensions_mut().insert(CurrentUser(user));
    Ok(next.run(request).await)
}

/// Inicia sesión. Si usuario y contraseña son correctos, responde con la
/// cookie de sesión (`Set-Cookie`).
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "sesión",
    request_body = LoginDto,
    responses(
        (status = 200, body = MeDto, description = "Sesión iniciada; llega la cookie"),
        (status = 401, body = ErrorDto, description = "Usuario o contraseña incorrectos"),
    )
)]
pub async fn login(
    State(state): State<AppState>,
    body: Result<Json<LoginDto>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body?;
    let session = match state.auth.login(&body.username, &body.password).await {
        Ok(s) => s,
        Err(AppError::Unauthorized) => {
            return Err(ApiError {
                status: StatusCode::UNAUTHORIZED,
                message: "usuario o contraseña incorrectos".into(),
            });
        }
        Err(e) => return Err(e.into()),
    };
    let mut response = Json(MeDto {
        username: session.user.username,
    })
    .into_response();
    response.headers_mut().insert(
        SET_COOKIE,
        session_cookie(&session.token, SESSION_TTL.num_seconds()),
    );
    Ok(response)
}

/// Cierra la sesión y borra la cookie. Responde 204 aunque no hubiera sesión.
#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "sesión",
    responses((status = 204, description = "Sesión cerrada"))
)]
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(token) = session_token(&headers) {
        state.auth.logout(&token).await?;
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(SET_COOKIE, session_cookie("", 0));
    Ok(response)
}

/// Usuario de la sesión actual.
#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    tag = "sesión",
    responses(
        (status = 200, body = MeDto),
        (status = 401, body = ErrorDto, description = "Sin sesión"),
    )
)]
pub async fn me(axum::Extension(CurrentUser(user)): axum::Extension<CurrentUser>) -> Json<MeDto> {
    Json(MeDto {
        username: user.username,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_found_among_other_cookies() {
        let mut h = HeaderMap::new();
        h.insert(
            COOKIE,
            HeaderValue::from_static("tema=oscuro; nids_session=abc123; otra=1"),
        );
        assert_eq!(session_token(&h), Some("abc123".into()));
    }

    #[test]
    fn missing_or_empty_cookie_is_none() {
        let mut h = HeaderMap::new();
        assert_eq!(session_token(&h), None);
        h.insert(COOKIE, HeaderValue::from_static("nids_session="));
        assert_eq!(session_token(&h), None);
    }

    #[test]
    fn cookie_is_http_only_and_same_site_strict() {
        let c = session_cookie("tok", 60);
        let text = c.to_str().unwrap_or_default();
        assert!(text.contains("HttpOnly"));
        assert!(text.contains("SameSite=Strict"));
        assert!(text.contains("Path=/api"));
    }
}
