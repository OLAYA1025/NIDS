//! Adaptador de PostgreSQL: implementa los puertos de `nids-application` con SQLx.
//!
//! Las consultas usan `sqlx::query` / `query_as` (comprobadas al ejecutarse) en
//! vez de las macros `query!` (comprobadas al compilar), que necesitan una base
//! de datos o un caché `.sqlx/` durante `cargo build`. Se puede cambiar más
//! adelante con `cargo sqlx prepare`.

mod alert_events;
mod alerts;
mod auth;
mod ingest;
mod network;
mod traffic;

use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_application::PortError;
use nids_application::ports::{DatabaseProbe, IngestProgressReader};
use nids_domain::health::IngestProgress;
use nids_domain::traffic::LanSubnet;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgPool, PgPoolOptions};

/// Migraciones de `backend/migrations/`, incrustadas en el binario al compilar.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Abre un *pool* de conexiones: un conjunto de conexiones abiertas que se
/// reutilizan, en vez de abrir una nueva por petición.
pub async fn connect(database_url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(10)
        // Si la base de datos no responde, fallar pronto en vez de colgarse.
        .acquire_timeout(Duration::from_secs(3))
        .connect(database_url)
        .await
}

/// Implementación de los puertos sobre un `PgPool`.
///
/// `#[derive(Clone)]` es barato: `PgPool` es por dentro un `Arc`, así que
/// clonarlo solo copia un puntero.
#[derive(Debug, Clone)]
pub struct PgStore {
    pub(crate) pool: PgPool,
    /// Subred del laboratorio: decide qué es host de la LAN y qué destino
    /// externo al resumir el tráfico.
    pub(crate) lan: LanSubnet,
}

impl PgStore {
    /// Con la subred por defecto (`192.168.50.0/24`).
    pub fn new(pool: PgPool) -> Self {
        Self::with_lan(pool, LanSubnet::default())
    }

    pub fn with_lan(pool: PgPool, lan: LanSubnet) -> Self {
        Self { pool, lan }
    }
}

#[async_trait]
impl DatabaseProbe for PgStore {
    async fn ping(&self) -> Result<(), PortError> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(PortError::new)
    }
}

#[async_trait]
impl IngestProgressReader for PgStore {
    async fn progress(&self) -> Result<Vec<IngestProgress>, PortError> {
        // Cada fila se lee como una tupla (nombre, hora opcional). `?` devuelve
        // el error al llamante si la consulta falla.
        let rows: Vec<(String, Option<DateTime<Utc>>)> =
            sqlx::query_as("SELECT file_name, last_line_at FROM ingest_offset ORDER BY file_name")
                .fetch_all(&self.pool)
                .await
                .map_err(PortError::new)?;
        Ok(rows
            .into_iter()
            .map(|(file, last_line_at)| IngestProgress { file, last_line_at })
            .collect())
    }
}
