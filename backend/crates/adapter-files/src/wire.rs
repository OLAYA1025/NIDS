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
use nids_domain::network::{DnsQuery, DnsResult, Lease, LeaseEvent};
use nids_domain::traffic::{Expiration, TrafficFlow};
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

#[derive(Deserialize)]
struct WireTrafficFlow {
    flow_id: Uuid,
    first_ts: DateTime<Utc>,
    last_ts: DateTime<Utc>,
    src_ip: IpAddr,
    src_port: u16,
    src_mac: String,
    dst_ip: IpAddr,
    dst_port: u16,
    dst_mac: String,
    protocol: u8,
    src2dst_bytes: u64,
    dst2src_bytes: u64,
    src2dst_packets: u64,
    dst2src_packets: u64,
    in_scope: bool,
    expiration: String,
}

#[derive(Deserialize)]
struct WireDns {
    ts: DateTime<Utc>,
    client_ip: IpAddr,
    qname: String,
    qtype: String,
    answers: Vec<IpAddr>,
    cached: bool,
    result: String,
}

#[derive(Deserialize)]
struct WireLease {
    ts: DateTime<Utc>,
    event: String,
    mac: String,
    ip: IpAddr,
    hostname: Option<String>,
    expires: Option<DateTime<Utc>>,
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
        Batch::TrafficFlows(out) => {
            let w: WireTrafficFlow = decode(&schemas.traffic_flow, line)?;
            if w.last_ts < w.first_ts {
                return Err("last_ts es anterior a first_ts".into());
            }
            out.push(TrafficFlow {
                flow_id: w.flow_id,
                first_ts: w.first_ts,
                last_ts: w.last_ts,
                src_ip: w.src_ip,
                src_port: w.src_port,
                src_mac: w.src_mac,
                dst_ip: w.dst_ip,
                dst_port: w.dst_port,
                dst_mac: w.dst_mac,
                protocol: w.protocol,
                src2dst_bytes: w.src2dst_bytes,
                dst2src_bytes: w.dst2src_bytes,
                src2dst_packets: w.src2dst_packets,
                dst2src_packets: w.dst2src_packets,
                in_scope: w.in_scope,
                expiration: parse_text::<Expiration>(&w.expiration)?,
            });
        }
        Batch::Dns(out) => {
            let w: WireDns = decode(&schemas.dns, line)?;
            out.push(DnsQuery {
                ts: w.ts,
                client_ip: w.client_ip,
                // Los nombres DNS no distinguen mayúsculas; el punto final
                // ("example.com.") es la forma absoluta del mismo nombre.
                qname: w.qname.trim_end_matches('.').to_ascii_lowercase(),
                qtype: w.qtype,
                answers: w.answers,
                cached: w.cached,
                result: parse_text::<DnsResult>(&w.result)?,
            });
        }
        Batch::Leases(out) => {
            let w: WireLease = decode(&schemas.lease, line)?;
            out.push(Lease {
                ts: w.ts,
                event: parse_text::<LeaseEvent>(&w.event)?,
                mac: w.mac,
                ip: w.ip,
                hostname: w.hostname.filter(|h| !h.trim().is_empty()),
                expires: w.expires,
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
