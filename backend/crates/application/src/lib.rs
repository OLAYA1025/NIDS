//! Capa de aplicación: casos de uso y puertos.
//!
//! - Un **puerto** es un *trait* (una interfaz) que dice qué necesita la
//!   aplicación del mundo exterior, sin decir cómo se hace. Lo implementan los
//!   adaptadores (`adapter-postgres`, más adelante el lector de ficheros...).
//! - Un **caso de uso** es una acción del sistema (`CheckHealth`). Solo
//!   conoce los puertos, así que en los tests se prueba con versiones falsas
//!   en memoria, sin base de datos.

pub mod alerts;
pub mod auth;
pub mod error;
pub mod health;
pub mod ingest;
pub mod network;
pub mod ports;
pub mod traffic;

pub use error::{AppError, PortError};
