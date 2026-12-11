//! Raíz de composición: el único sitio que conoce todas las piezas.
//!
//! Crea los adaptadores concretos (PostgreSQL, ficheros, HTTP), los pasa a
//! los casos de uso y devuelve el router listo para servir. `main.rs` lo usa
//! para arrancar el servidor y los tests de `tests/` para probar la API de
//! punta a punta, con exactamente las mismas piezas.

pub mod config;
pub mod workers;

use std::sync::Arc;

use axum::Router;
use nids_adapter_files::{JsonlDirectory, SchemaError};
use nids_adapter_http::stream::AlertBroadcast;
use nids_adapter_http::{AppState, router};
use nids_adapter_postgres::PgStore;
use nids_adapter_security::{Argon2Hasher, RandomTokens};
use nids_application::alerts::AlertService;
use nids_application::auth::AuthService;
use nids_application::health::CheckHealth;
use nids_application::ingest::IngestFile;
use nids_application::ports::{Clock, SystemClock};
use nids_application::traffic::TrafficService;
use nids_domain::ingest::ContractFile;
use nids_domain::traffic::LanSubnet;
use sqlx::PgPool;

/// Las piezas compartidas, creadas una sola vez.
#[derive(Clone)]
pub struct Components {
    pub store: Arc<PgStore>,
    pub clock: Arc<dyn Clock>,
    /// Canal en tiempo real: la ingesta y el servicio de alertas publican en
    /// él y `/stream` lo reparte a los navegadores.
    pub stream: Arc<AlertBroadcast>,
}

impl std::fmt::Debug for Components {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Components").finish_non_exhaustive()
    }
}

impl Components {
    /// Con la subred por defecto (`192.168.50.0/24`).
    pub fn new(pool: PgPool) -> Self {
        Self::with_lan(pool, LanSubnet::default())
    }

    pub fn with_lan(pool: PgPool, lan: LanSubnet) -> Self {
        Self {
            store: Arc::new(PgStore::with_lan(pool, lan)),
            clock: Arc::new(SystemClock),
            stream: Arc::default(),
        }
    }

    /// El router HTTP con todos los casos de uso conectados.
    ///
    /// `PgStore` implementa varios puertos, así que el mismo valor (dentro de
    /// un `Arc`) se pasa a todos los casos de uso que lo necesitan.
    pub fn router(&self) -> Router {
        let store = self.store.clone();
        router(AppState {
            health: Arc::new(CheckHealth::new(
                store.clone(),
                store.clone(),
                self.clock.clone(),
            )),
            alerts: Arc::new(AlertService::new(
                store.clone(),
                store,
                self.stream.clone(),
                self.clock.clone(),
            )),
            auth: Arc::new(self.auth()),
            traffic: Arc::new(TrafficService::new(self.store.clone(), self.clock.clone())),
            stream: self.stream.clone(),
        })
    }

    /// Casos de uso de la cuenta (también los usa `create-user`).
    pub fn auth(&self) -> AuthService {
        AuthService::new(
            self.store.clone(),
            Arc::new(Argon2Hasher),
            Arc::new(RandomTokens),
            self.clock.clone(),
        )
    }

    /// Un caso de uso de ingesta por fichero del contrato.
    pub fn ingesters(&self, source: Arc<JsonlDirectory>) -> Vec<IngestFile> {
        ContractFile::ALL
            .iter()
            .map(|file| {
                IngestFile::new(
                    *file,
                    source.clone(),
                    self.store.clone(),
                    self.stream.clone(),
                    self.clock.clone(),
                )
            })
            .collect()
    }
}

/// Lector del directorio de datos (compila los esquemas del contrato).
pub fn data_source(dir: &std::path::Path) -> Result<Arc<JsonlDirectory>, SchemaError> {
    Ok(Arc::new(JsonlDirectory::new(dir)?))
}
