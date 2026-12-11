//! Formato de las horas en la API: el mismo que el del contrato.

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serializer;

/// ISO 8601 en UTC con milisegundos y `Z`, o `null`.
pub fn option<S: Serializer>(
    value: &Option<DateTime<Utc>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match value {
        Some(ts) => serializer.serialize_some(&ts.to_rfc3339_opts(SecondsFormat::Millis, true)),
        None => serializer.serialize_none(),
    }
}
