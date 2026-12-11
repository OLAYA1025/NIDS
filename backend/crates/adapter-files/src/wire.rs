//! Formato "de cable": cómo viene cada línea en JSON, y su conversión a los
//! tipos del dominio.
//!
//! Primero se valida el JSON con el esquema (así el motivo del rechazo es el
//! mismo que daría `nids.contract check`); luego `serde` lo convierte a un
//! `struct`. Los campos desconocidos se ignoran, como pide el contrato.

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use jsonschema::Validator;
use nids_domain::contract::{Alert, AlertRole, AttackLabel, FlowAlert};
use nids_domain::ingest::Batch;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use uuid::Uuid;

use crate::schemas::Schemas;

#[derive(Deserialize)]
struct WireAlert {
    alert_id: Uuid,
    ts: DateTime<Utc>,
    label: String,
    role: String,
    ip: IpAddr,
    target: Option<IpAddr>,
    flows: u32,
    confidence: f64,
    first_ts: DateTime<Utc>,
    last_ts: DateTime<Utc>,
    dst_ports: Vec<u16>,
    peers: u32,
    flow_ids: Vec<Uuid>,
}

#[derive(Deserialize)]
struct WireFlowAlert {
    flow_id: Uuid,
    ts: DateTime<Utc>,
    src_ip: IpAddr,
    src_port: u16,
    dst_ip: IpAddr,
    dst_port: u16,
    protocol: u8,
    label: String,
    confidence: f64,
    alert_id: Option<Uuid>,
}

/// Valida `line` y la añade al lote. Devuelve el motivo si es inválida.
pub(crate) fn parse_into(schemas: &Schemas, line: &[u8], batch: &mut Batch) -> Result<(), String> {
    match batch {
        Batch::Alerts(out) => {
            let w: WireAlert = decode(&schemas.alert, line)?;
            out.push(Alert {
                alert_id: w.alert_id,
                ts: w.ts,
                label: parse_text::<AttackLabel>(&w.label)?,
                role: parse_text::<AlertRole>(&w.role)?,
                ip: w.ip,
                target: w.target,
                flows: w.flows,
                confidence: w.confidence,
                first_ts: w.first_ts,
                last_ts: w.last_ts,
                dst_ports: w.dst_ports,
                peers: w.peers,
                flow_ids: w.flow_ids,
            });
        }
        Batch::AlertFlows(out) => {
            let w: WireFlowAlert = decode(&schemas.flow_alert, line)?;
            out.push(FlowAlert {
                flow_id: w.flow_id,
                ts: w.ts,
                src_ip: w.src_ip,
                src_port: w.src_port,
                dst_ip: w.dst_ip,
                dst_port: w.dst_port,
                protocol: w.protocol,
                label: parse_text::<AttackLabel>(&w.label)?,
                confidence: w.confidence,
                alert_id: w.alert_id,
            });
        }
    }
    Ok(())
}

/// JSON -> esquema -> `struct`. Cada paso da un motivo legible si falla.
fn decode<T: DeserializeOwned>(validator: &Validator, line: &[u8]) -> Result<T, String> {
    let value: Value = serde_json::from_slice(line).map_err(|e| format!("no es JSON: {e}"))?;
    if let Err(err) = validator.validate(&value) {
        let path = err.instance_path().to_string();
        let at = if path.is_empty() {
            "/".to_owned()
        } else {
            path
        };
        return Err(format!("no cumple el esquema en {at}: {err}"));
    }
    serde_json::from_value(value).map_err(|e| format!("valor fuera de rango: {e}"))
}

fn parse_text<T>(text: &str) -> Result<T, String>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    text.parse::<T>().map_err(|e| e.to_string())
}
