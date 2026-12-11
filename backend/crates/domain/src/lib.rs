//! Dominio del backend del panel NIDS.
//!
//! Aquí solo hay tipos y reglas del negocio, sin bases de datos, HTTP ni
//! ficheros. Por eso este crate no depende de `sqlx` ni de `axum`: si alguien
//! intenta usarlos aquí, `cargo build` falla porque no están en su `Cargo.toml`.

pub mod health;
