//! API HTTP del panel, bajo `/api/v1`, y su documentación, en `/api/docs`.

mod alerts;
mod auth;
mod destinations;
mod devices;
mod error;
mod export;
mod health;
mod params;
mod stream;
mod time;
mod traffic;
mod triage;

use std::sync::Arc;

use axum::extract::FromRef;
use axum::{Router, middleware};
use sqlx::PgPool;
use sqlx::types::ipnet::IpNet;
use tokio::sync::Mutex;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, SecurityRequirement, SecurityScheme};
use utoipa::openapi::{Components, Content, OpenApi as Document, Ref, ResponseBuilder};
use utoipa::{OpenApi, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use utoipa_swagger_ui::SwaggerUi;

use crate::auth::LoginThrottle;
use crate::enrichment::Enrichment;
use crate::events::AlertEvents;
use error::{ApiError, ErrorBody};

#[derive(OpenApi)]
#[openapi(info(
    title = "Panel NIDS",
    description = "Horas en ISO 8601, UTC, con milisegundos y `Z`."
))]
struct ApiDoc;

#[derive(Clone, FromRef)]
struct AppState {
    pool: PgPool,
    events: AlertEvents,
    lan: IpNet,
    enrichment: Arc<Enrichment>,
    throttle: Arc<Mutex<LoginThrottle>>,
}

pub fn router(
    pool: PgPool,
    events: AlertEvents,
    lan: IpNet,
    enrichment: Arc<Enrichment>,
) -> Router {
    let state = AppState {
        pool,
        events,
        lan,
        enrichment,
        throttle: Arc::default(),
    };
    // `routes!` registra la ruta y la documenta a la vez: no pueden desajustarse.
    let open = OpenApiRouter::new()
        .routes(routes!(health::health))
        .routes(routes!(auth::login));
    // Toda ruta nueva va aquí, salvo que deba verse sin haber entrado.
    let mut protected = OpenApiRouter::new()
        .routes(routes!(auth::logout))
        .routes(routes!(auth::me))
        .routes(routes!(alerts::list))
        .routes(routes!(export::export))
        .routes(routes!(alerts::detail))
        .routes(routes!(alerts::flows))
        .routes(routes!(triage::change_status))
        .routes(routes!(triage::add_note))
        .routes(routes!(triage::history))
        .routes(routes!(stream::stream))
        .routes(routes!(traffic::overview))
        .routes(routes!(traffic::series))
        .routes(routes!(traffic::top_hosts))
        .routes(routes!(traffic::top_conversations))
        .routes(routes!(destinations::countries))
        .routes(routes!(destinations::asns))
        .routes(routes!(destinations::domains))
        .routes(routes!(devices::list))
        .routes(routes!(devices::detail))
        .routes(routes!(devices::device_traffic))
        .routes(routes!(devices::conversations))
        .routes(routes!(devices::domains))
        .routes(routes!(devices::device_alerts))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_session,
        ));
    document_session(protected.get_openapi_mut());
    let (router, api) = OpenApiRouter::with_openapi(ApiDoc::openapi())
        .nest("/api/v1", open.merge(protected))
        .split_for_parts();

    router
        .merge(SwaggerUi::new("/api/docs").url("/api/docs/openapi.json", api))
        .fallback(async || ApiError::NotFound)
        .method_not_allowed_fallback(async || ApiError::MethodNotAllowed)
        .with_state(state)
}

/// Apunta en la documentación que estas rutas piden sesión y pueden dar 401.
fn document_session(api: &mut Document) {
    const SCHEME: &str = "session";
    let cookie = SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new(auth::COOKIE)));
    api.components
        .get_or_insert_with(Components::new)
        .add_security_scheme(SCHEME, cookie);

    let unauthorized = ResponseBuilder::new()
        .description("Falta la sesión o ha caducado")
        .content(
            "application/json",
            Content::new(Some(Ref::from_schema_name(ErrorBody::name()))),
        )
        .build();
    for item in api.paths.paths.values_mut() {
        let operations = [
            &mut item.get,
            &mut item.post,
            &mut item.patch,
            &mut item.put,
            &mut item.delete,
        ];
        for operation in operations.into_iter().flatten() {
            operation.security = Some(vec![SecurityRequirement::new(SCHEME, [""; 0])]);
            operation
                .responses
                .responses
                .insert("401".into(), unauthorized.clone().into());
        }
    }
}
