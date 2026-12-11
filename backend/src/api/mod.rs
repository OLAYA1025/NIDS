//! API HTTP del panel, bajo `/api/v1`.

mod health;
mod time;

use axum::Router;
use axum::routing::get;
use sqlx::PgPool;

pub fn router(pool: PgPool) -> Router {
    let v1 = Router::new().route("/health", get(health::health));
    Router::new().nest("/api/v1", v1).with_state(pool)
}
