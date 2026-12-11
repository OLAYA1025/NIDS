//! Reglas de lectura de los ficheros del contrato ("Reglas de lectura" en
//! `docs/fase2/contrato.md`).

use crate::contract::{Alert, FlowAlert};
use crate::network::{DnsQuery, Lease};
use crate::traffic::TrafficFlow;

text_enum! {
    /// Los ficheros del contrato que ingiere el backend. Los nombres son fijos.
    /// `alerts.lowconf.jsonl` no está: se ignora en esta fase.
    ContractFile {
        Alerts => "alerts.jsonl",
        AlertFlows => "alerts.flows.jsonl",
        TrafficFlows => "traffic.flows.jsonl",
        Dns => "dns.jsonl",
        Leases => "leases.jsonl",
    }
}

impl ContractFile {
    /// Nombre del fichero dentro del directorio de datos.
    pub fn file_name(self) -> &'static str {
        self.as_str()
    }
}

/// Hasta dónde se ha leído un fichero.
///
/// `fingerprint` es una huella de la primera línea: si cambia, el fichero se
/// ha sustituido por otro. Se usa en vez del número de inodo de la guía porque
/// funciona igual en Linux y en Windows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cursor {
    /// Bytes ya procesados desde el principio del fichero. Siempre cae justo
    /// después de un salto de línea.
    pub offset: u64,
    pub fingerprint: Option<String>,
}

impl Cursor {
    /// El principio de un fichero que aún no se ha leído.
    pub fn start() -> Self {
        Self::default()
    }
}

/// ¿Hay que volver a leer el fichero desde el principio?
///
/// - Si mide menos que lo ya leído, se ha truncado o sustituido.
/// - Si su primera línea ha cambiado, es otro fichero con el mismo nombre.
/// - Si antes tenía primera línea completa y ahora no, también es otro fichero
///   (uno nuevo que aún se está escribiendo).
///
/// Releer es seguro gracias a la idempotencia: las filas ya guardadas no se
/// duplican.
pub fn must_restart(stored: &Cursor, file_len: u64, fingerprint: Option<&str>) -> bool {
    if file_len < stored.offset {
        return true;
    }
    match (stored.fingerprint.as_deref(), fingerprint) {
        (Some(old), Some(new)) => old != new,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

/// Registros válidos leídos de un fichero, ya con su tipo.
#[derive(Debug, Clone, PartialEq)]
pub enum Batch {
    Alerts(Vec<Alert>),
    AlertFlows(Vec<FlowAlert>),
    TrafficFlows(Vec<TrafficFlow>),
    Dns(Vec<DnsQuery>),
    Leases(Vec<Lease>),
}

impl Batch {
    /// Lote vacío del tipo que corresponde a `file`.
    pub fn empty(file: ContractFile) -> Self {
        match file {
            ContractFile::Alerts => Batch::Alerts(Vec::new()),
            ContractFile::AlertFlows => Batch::AlertFlows(Vec::new()),
            ContractFile::TrafficFlows => Batch::TrafficFlows(Vec::new()),
            ContractFile::Dns => Batch::Dns(Vec::new()),
            ContractFile::Leases => Batch::Leases(Vec::new()),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Batch::Alerts(v) => v.len(),
            Batch::AlertFlows(v) => v.len(),
            Batch::TrafficFlows(v) => v.len(),
            Batch::Dns(v) => v.len(),
            Batch::Leases(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Una línea que no es JSON o no cumple el esquema. Se registra y se salta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidLine {
    /// Posición (en bytes) donde empieza la línea dentro del fichero.
    pub offset: u64,
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cursor(offset: u64, fp: Option<&str>) -> Cursor {
        Cursor {
            offset,
            fingerprint: fp.map(str::to_owned),
        }
    }

    #[test]
    fn same_file_that_grew_is_continued() {
        assert!(!must_restart(&cursor(100, Some("a")), 150, Some("a")));
    }

    #[test]
    fn same_file_without_new_data_is_continued() {
        assert!(!must_restart(&cursor(100, Some("a")), 100, Some("a")));
    }

    #[test]
    fn truncated_file_is_read_again() {
        assert!(must_restart(&cursor(100, Some("a")), 40, Some("a")));
    }

    #[test]
    fn replaced_file_with_new_first_line_is_read_again() {
        assert!(must_restart(&cursor(100, Some("a")), 500, Some("b")));
    }

    #[test]
    fn replaced_file_still_writing_its_first_line_is_read_again() {
        assert!(must_restart(&cursor(100, Some("a")), 120, None));
    }

    #[test]
    fn new_file_is_not_a_restart() {
        assert!(!must_restart(&Cursor::start(), 0, None));
        assert!(!must_restart(&Cursor::start(), 80, Some("a")));
    }

    #[test]
    fn contract_file_names_are_fixed() {
        assert_eq!(ContractFile::Alerts.file_name(), "alerts.jsonl");
        assert_eq!(ContractFile::AlertFlows.file_name(), "alerts.flows.jsonl");
    }
}
