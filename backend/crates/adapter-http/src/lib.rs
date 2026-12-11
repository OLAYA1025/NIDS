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
pub mod dto;
pub mod error;
mod health;

use std::sync::Arc;

use axum::routing::get;
use axum::{Json, Router};
use nids_application::alerts::AlertService;
use nids_application::health::HealthQuery;
use utoipa::OpenApi;
use utoipa_scalar::{Scalar, Servable};

/// Estado compartido por todos los handlers: los casos de uso que necesitan.
///
/// Axum clona el estado en cada petición; por eso guarda `Arc`s (clonar un
/// `Arc` solo copia un puntero).
#[derive(Clone)]
pub struct AppState {
    pub health: Arc<dyn HealthQuery>,
    pub alerts: Arc<AlertService>,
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
                       Los listados aceptan `from`, `to`, `page` y `page_size`."
    ),
    paths(health::health, alerts::list, alerts::detail, alerts::flows),
    tags(
        (name = "sistema", description = "Estado del backend"),
        (name = "alertas", description = "Ataques detectados y sus flujos"),
    )
)]
#[derive(Debug)]
pub struct ApiDoc;

/// Todas las rutas: la API bajo `/api/v1` y la documentación bajo `/api`.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health::health))
        .route("/alerts", get(alerts::list))
        .route("/alerts/{id}", get(alerts::detail))
        .route("/alerts/{id}/flows", get(alerts::flows));

    Router::new()
        .nest("/api/v1", api)
        .with_state(state)
        .route(
            "/api/openapi.json",
            get(|| async { Json(ApiDoc::openapi()) }),
        )
        .merge(Scalar::with_url("/api/docs", ApiDoc::openapi()))
}

#[cfg(test)]
mod tests;
