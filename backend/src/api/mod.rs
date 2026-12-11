//! API HTTP del panel, bajo `/api/v1`, y su documentación, en `/api/docs`.

mod alerts;
mod error;
mod health;
mod params;
mod time;

use axum::Router;
use sqlx::PgPool;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use utoipa_swagger_ui::SwaggerUi;

use error::ApiError;

#[derive(OpenApi)]
#[openapi(info(
    title = "Panel NIDS",
    description = "Horas en ISO 8601, UTC, con milisegundos y `Z`."
))]
struct ApiDoc;

pub fn router(pool: PgPool) -> Router {
    // `routes!` registra la ruta y la documenta a la vez: no pueden desajustarse.
    let v1 = OpenApiRouter::new()
        .routes(routes!(health::health))
        .routes(routes!(alerts::list))
        .routes(routes!(alerts::detail))
        .routes(routes!(alerts::flows));
    let (router, api) = OpenApiRouter::with_openapi(ApiDoc::openapi())
        .nest("/api/v1", v1)
        .split_for_parts();

    router
        .merge(SwaggerUi::new("/api/docs").url("/api/docs/openapi.json", api))
        .fallback(async || ApiError::NotFound)
        .method_not_allowed_fallback(async || ApiError::MethodNotAllowed)
        .with_state(pool)
}
