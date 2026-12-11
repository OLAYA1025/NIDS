//! Registros del contrato de datos (`contract/v1/`), ya validados.
//!
//! El adaptador de ficheros convierte cada línea JSON en uno de estos tipos.
//! Si una línea llega hasta aquí, cumple el esquema: el resto del programa no
//! tiene que volver a comprobarlo.

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use uuid::Uuid;

text_enum! {
    /// Clase de ataque que predice el modelo.
    AttackLabel {
        PortScan => "PortScan",
        DoS => "DoS",
        DDoS => "DDoS",
        FuerzaBruta => "FuerzaBruta",
    }
}

text_enum! {
    /// Papel de la IP de una alerta agregada: atacante (`origen`) o víctima de
    /// varios atacantes (`destino`, típico de un DDoS).
    AlertRole {
        Origen => "origen",
        Destino => "destino",
    }
}

/// Una línea de `alerts.jsonl`: una alerta agregada, es decir, un ataque.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub alert_id: Uuid,
    pub ts: DateTime<Utc>,
    pub label: AttackLabel,
    pub role: AlertRole,
    pub ip: IpAddr,
    pub target: Option<IpAddr>,
    pub flows: u32,
    pub confidence: f64,
    pub first_ts: DateTime<Utc>,
    pub last_ts: DateTime<Utc>,
    pub dst_ports: Vec<u16>,
    pub peers: u32,
    pub flow_ids: Vec<Uuid>,
}

/// Una línea de `alerts.flows.jsonl`: un flujo que el modelo marca como ataque.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowAlert {
    pub flow_id: Uuid,
    pub ts: DateTime<Utc>,
    pub src_ip: IpAddr,
    pub src_port: u16,
    pub dst_ip: IpAddr,
    pub dst_port: u16,
    pub protocol: u8,
    pub label: AttackLabel,
    pub confidence: f64,
    /// Alerta agregada a la que pertenece, si el detector ya la conocía al
    /// escribir el flujo. Ver "Cómo se enlazan alertas y flujos" en el contrato.
    pub alert_id: Option<Uuid>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_round_trip_through_text() {
        for label in AttackLabel::ALL {
            assert_eq!(label.as_str().parse::<AttackLabel>(), Ok(*label));
        }
    }

    #[test]
    fn unknown_label_is_rejected() {
        let err = "Benigno".parse::<AttackLabel>().err();
        assert_eq!(err.map(|e| e.value), Some("Benigno".to_owned()));
    }
}
