//! Adaptador HTTP (Axum): traduce peticiones HTTP a casos de uso y su
//! resultado a JSON.
//!
//! Los tipos que se envían como JSON (`*Dto`) viven aquí y no en el dominio,
//! para que el dominio no dependa de `serde` ni del formato de la API.
//!
//! - `/api/v1/...`: la API.
//! - `/api/openapi.json`: la especificación OpenAPI (el frontend genera sus
//!   tipos de TypeScript a partir de ella).
//! - `/api/docs`: la documentación navegable de la API.

mod alerts;
pub mod auth;
pub mod dto;
pub mod error;
mod health;
mod network;
pub mod stream;
pub(crate) mod traffic;

use std::sync::Arc;

use axum::middleware::from_fn_with_state;
use axum::routing::{get, post};
use axum::{Json, Router};
use nids_application::alerts::AlertService;
use nids_application::auth::AuthService;
use nids_application::health::HealthQuery;
use nids_application::network::NetworkService;
use nids_application::traffic::TrafficService;
use utoipa::OpenApi;
use utoipa_scalar::{Scalar, Servable};

use crate::stream::AlertBroadcast;

/// Estado compartido por todos los handlers: los casos de uso que necesitan.
///
/// Axum clona el estado en cada petición; por eso guarda `Arc`s (clonar un
/// `Arc` solo copia un puntero).
#[derive(Clone)]
pub struct AppState {
    pub health: Arc<dyn HealthQuery>,
    pub alerts: Arc<AlertService>,
    pub auth: Arc<AuthService>,
    pub traffic: Arc<TrafficService>,
    pub network: Arc<NetworkService>,
    /// Canal de avisos en tiempo real (`/stream`).
    pub stream: Arc<AlertBroadcast>,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState").finish_non_exhaustive()
    }
}

/// La especificación OpenAPI, generada a partir de las anotaciones
/// `#[utoipa::path]` de cada handler.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "NIDS — API del panel",
        version = "1",
        description = "API del backend del NIDS. Horas en ISO 8601 (UTC, milisegundos). \
                       Los listados aceptan `from`, `to`, `page` y `page_size`. \
                       Todas las rutas salvo `/health` y `/auth/login` exigen la \
                       cookie de sesión `nids_session` (se obtiene con `/auth/login`); \
                       sin ella responden 401. Avisos en tiempo real en `/stream` (SSE)."
    ),
    paths(
        health::health,
        auth::login,
        auth::logout,
        auth::me,
        alerts::list,
        alerts::detail,
        alerts::flows,
        alerts::change_status,
        alerts::add_note,
        alerts::events,
        stream::stream,
        traffic::series,
        traffic::top_hosts,
        traffic::top_conversations,
        network::overview,
        network::countries,
        network::asns,
        network::domains,
        network::devices,
        network::device,
        network::device_traffic,
        network::device_conversations,
        network::device_domains,
        network::device_alerts,
        network::export,
    ),
    tags(
        (name = "sistema", description = "Estado del backend"),
        (name = "sesión", description = "Inicio y cierre de sesión"),
        (name = "tráfico", description = "Volumen de la red, hosts y conversaciones"),
        (name = "destinos", description = "Países, redes (ASN) y dominios de destino"),
        (name = "dispositivos", description = "Inventario de la LAN"),
        (name = "red", description = "Resumen"),
        (name = "alertas", description = "Ataques detectados y sus flujos"),
    )
)]
#[derive(Debug)]
pub struct ApiDoc;

/// Todas las rutas: la API bajo `/api/v1` y la documentación bajo `/api`.
///
/// Las rutas protegidas llevan el middleware `require_session` (con
/// `route_layer`, que solo se aplica a las rutas que existen: una ruta
/// inventada sigue dando 404 y no 401).
pub fn router(state: AppState) -> Router {
    let public = Router::new()
        .route("/health", get(health::health))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout));

    let protected = Router::new()
        .route("/auth/me", get(auth::me))
        .route("/alerts", get(alerts::list))
        // Ruta fija: axum la prefiere a `/alerts/{id}`, así que "export"
        // nunca se toma por un id.
        .route("/alerts/export", get(network::export))
        .route(
            "/alerts/{id}",
            get(alerts::detail).patch(alerts::change_status),
        )
        .route("/alerts/{id}/flows", get(alerts::flows))
        .route("/alerts/{id}/notes", post(alerts::add_note))
        .route("/alerts/{id}/events", get(alerts::events))
        .route("/stream", get(stream::stream))
        .route("/overview", get(network::overview))
        .route("/destinations/countries", get(network::countries))
        .route("/destinations/asns", get(network::asns))
        .route("/destinations/domains", get(network::domains))
        .route("/devices", get(network::devices))
        .route("/devices/{mac}", get(network::device))
        .route("/devices/{mac}/traffic", get(network::device_traffic))
        .route(
            "/devices/{mac}/conversations",
            get(network::device_conversations),
        )
        .route("/devices/{mac}/domains", get(network::device_domains))
        .route("/devices/{mac}/alerts", get(network::device_alerts))
        .route("/traffic/series", get(traffic::series))
        .route("/traffic/top-hosts", get(traffic::top_hosts))
        .route(
            "/traffic/top-conversations",
            get(traffic::top_conversations),
        )
        .route_layer(from_fn_with_state(state.clone(), auth::require_session));

    Router::new()
        .nest("/api/v1", public.merge(protected))
        .with_state(state)
        .route(
            "/api/openapi.json",
            get(|| async { Json(ApiDoc::openapi()) }),
        )
        .merge(Scalar::with_url("/api/docs", ApiDoc::openapi()))
}

#[cfg(test)]
mod tests;
