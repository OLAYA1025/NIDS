//! Los JSON Schema de `contract/v1/`, incrustados al compilar y compilados una
//! sola vez al arrancar. Son los mismos ficheros que usa Python
//! (`nids.contract check`), así que backend y detector validan igual.

use jsonschema::Validator;
use serde_json::Value;

use crate::SchemaError;

// `include_str!` copia el fichero dentro del binario al compilar: el backend
// no depende de encontrar `contract/` al ejecutarse.
const ALERT: &str = include_str!("../../../../contract/v1/alert.schema.json");
const FLOW_ALERT: &str = include_str!("../../../../contract/v1/flow_alert.schema.json");
const TRAFFIC_FLOW: &str = include_str!("../../../../contract/v1/traffic_flow.schema.json");
const DNS: &str = include_str!("../../../../contract/v1/dns.schema.json");
const LEASE: &str = include_str!("../../../../contract/v1/lease.schema.json");

/// Validadores ya compilados, uno por tipo de línea.
#[derive(Debug)]
pub(crate) struct Schemas {
    pub alert: Validator,
    pub flow_alert: Validator,
    pub traffic_flow: Validator,
    pub dns: Validator,
    pub lease: Validator,
}

impl Schemas {
    pub fn compile() -> Result<Self, SchemaError> {
        Ok(Self {
            alert: compile(ALERT)?,
            flow_alert: compile(FLOW_ALERT)?,
            traffic_flow: compile(TRAFFIC_FLOW)?,
            dns: compile(DNS)?,
            lease: compile(LEASE)?,
        })
    }
}

fn compile(text: &str) -> Result<Validator, SchemaError> {
    let schema: Value = serde_json::from_str(text).map_err(|e| SchemaError(e.to_string()))?;
    jsonschema::options()
        // Comprueba también `format` (uuid, ipv4...), que por defecto solo
        // sería informativo.
        .should_validate_formats(true)
        .build(&schema)
        .map_err(|e| SchemaError(e.to_string()))
}
