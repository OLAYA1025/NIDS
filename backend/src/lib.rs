//! Backend del panel NIDS: ingesta de los ficheros del contrato y API HTTP.

pub mod api;
pub mod auth;
pub mod config;
pub mod db;
pub mod enrichment;
pub mod events;
pub mod ingest;
pub mod retention;
