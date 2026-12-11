//! Estado que el panel añade a una alerta, sin tocar los datos del modelo.

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use uuid::Uuid;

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

text_enum! {
    /// Tipo de entrada del historial de una alerta.
    EventKind {
        Estado => "estado",
        Nota => "nota",
    }
}

/// Una entrada del historial: un cambio de estado (con nota opcional) o una
/// nota suelta. Nunca se edita ni se borra.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertEvent {
    pub id: i64,
    pub alert_id: Uuid,
    pub kind: EventKind,
    /// Estado nuevo (solo en `Estado`).
    pub status: Option<AlertStatus>,
    pub note: Option<String>,
    pub username: String,
    pub at: DateTime<Utc>,
}

/// Longitud máxima de una nota.
pub const MAX_NOTE_CHARS: usize = 2000;

/// Limpia una nota: quita espacios sobrantes y rechaza las vacías o enormes.
pub fn clean_note(note: &str) -> Result<String, String> {
    let note = note.trim();
    if note.is_empty() {
        return Err("la nota está vacía".into());
    }
    if note.chars().count() > MAX_NOTE_CHARS {
        return Err(format!(
            "la nota no puede pasar de {MAX_NOTE_CHARS} caracteres"
        ));
    }
    Ok(note.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_trimmed_and_bounded() {
        assert_eq!(clean_note("  hola  "), Ok("hola".into()));
        assert!(clean_note("   ").is_err());
        assert!(clean_note(&"x".repeat(MAX_NOTE_CHARS + 1)).is_err());
    }

    #[test]
    fn statuses_use_contract_text() {
        let texts: Vec<_> = AlertStatus::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(texts, ["nueva", "revisada", "falsa_alarma"]);
    }
}
