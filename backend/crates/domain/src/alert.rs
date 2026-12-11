//! Estado que el panel añade a una alerta, sin tocar los datos del modelo.

use std::net::IpAddr;

use crate::contract::{Alert, AttackLabel};
use crate::query::TimeRange;

text_enum! {
    /// Estado de revisión de una alerta. Toda alerta nace `nueva`.
    AlertStatus {
        Nueva => "nueva",
        Revisada => "revisada",
        FalsaAlarma => "falsa_alarma",
    }
}

/// Una alerta guardada: los datos del modelo más su estado de revisión.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertRecord {
    pub alert: Alert,
    pub status: AlertStatus,
}

/// Filtros de `GET /alerts`. `ip` encuentra la alerta tanto si esa IP es la
/// principal (`ip`) como si es el objetivo (`target`).
#[derive(Debug, Clone, PartialEq)]
pub struct AlertFilter {
    pub range: TimeRange,
    pub status: Option<AlertStatus>,
    pub label: Option<AttackLabel>,
    pub ip: Option<IpAddr>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_use_contract_text() {
        let texts: Vec<_> = AlertStatus::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(texts, ["nueva", "revisada", "falsa_alarma"]);
    }
}
