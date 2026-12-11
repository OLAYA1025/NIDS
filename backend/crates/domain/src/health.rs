//! Estado de salud del backend: ¿funciona la base de datos y siguen llegando datos?
//!
//! El panel muestra un aviso si el detector lleva rato sin escribir. La regla
//! vive aquí, en el dominio, para poder probarla sin base de datos.

use chrono::{DateTime, TimeDelta, Utc};

/// Tiempo sin líneas nuevas a partir del cual un fichero se considera parado.
///
/// El detector emite un flujo cuando lleva 15 s inactivo y la ingesta lee
/// cada segundo, así que 5 minutos sin nada indica que algo se ha parado.
pub const STALE_AFTER: TimeDelta = TimeDelta::minutes(5);

/// Progreso de la ingesta de un fichero del contrato, tal como lo guarda la
/// base de datos: su nombre y cuándo se ingirió su última línea (si alguna).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestProgress {
    pub file: String,
    pub last_line_at: Option<DateTime<Utc>>,
}

/// Salud de un fichero: su progreso y si está parado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHealth {
    pub file: String,
    pub last_line_at: Option<DateTime<Utc>>,
    pub stale: bool,
}

/// Estado global del servicio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatus {
    /// La base de datos responde y al menos un fichero recibe datos.
    Ok,
    /// Algo falla: la base de datos no responde o no llegan datos.
    Degraded,
}

/// Informe completo de salud.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthReport {
    pub status: ServiceStatus,
    pub database_ok: bool,
    /// `true` si algún fichero ha recibido una línea hace menos de [`STALE_AFTER`].
    pub data_flowing: bool,
    pub files: Vec<FileHealth>,
}

impl HealthReport {
    /// Aplica la regla de salud a lo que se sabe en el instante `now`.
    ///
    /// - Un fichero está parado si nunca ha recibido líneas o si la última
    ///   llegó hace [`STALE_AFTER`] o más.
    /// - Los datos fluyen si algún fichero no está parado. No se exige que
    ///   lo estén todos: `dns.jsonl` y `leases.jsonl` solo existen si el
    ///   colector está en marcha.
    /// - El estado es `Ok` solo si la base de datos responde y fluyen datos.
    pub fn evaluate(database_ok: bool, progress: Vec<IngestProgress>, now: DateTime<Utc>) -> Self {
        // `into_iter()` consume el vector: cada `IngestProgress` se mueve
        // dentro del `FileHealth` nuevo, sin copiar sus `String`.
        let files: Vec<FileHealth> = progress
            .into_iter()
            .map(|p| FileHealth {
                stale: is_stale(p.last_line_at, now),
                file: p.file,
                last_line_at: p.last_line_at,
            })
            .collect();
        let data_flowing = files.iter().any(|f| !f.stale);
        let status = if database_ok && data_flowing {
            ServiceStatus::Ok
        } else {
            ServiceStatus::Degraded
        };
        Self {
            status,
            database_ok,
            data_flowing,
            files,
        }
    }
}

fn is_stale(last_line_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    match last_line_at {
        None => true,
        Some(t) => now - t >= STALE_AFTER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32, s: u32) -> DateTime<Utc> {
        // `single()` devuelve `None` si la hora no existe; en UTC siempre existe.
        Utc.with_ymd_and_hms(2026, 12, 10, h, m, s)
            .single()
            .unwrap_or_default()
    }

    fn progress(file: &str, last: Option<DateTime<Utc>>) -> IngestProgress {
        IngestProgress {
            file: file.to_owned(),
            last_line_at: last,
        }
    }

    #[test]
    fn recent_line_means_data_flowing_and_ok() {
        let now = at(12, 0, 0);
        let report = HealthReport::evaluate(
            true,
            vec![progress("alerts.jsonl", Some(at(11, 59, 0)))],
            now,
        );
        assert_eq!(report.status, ServiceStatus::Ok);
        assert!(report.data_flowing);
        assert!(!report.files[0].stale);
    }

    #[test]
    fn line_exactly_at_threshold_is_stale() {
        let now = at(12, 0, 0);
        let report = HealthReport::evaluate(
            true,
            vec![progress("alerts.jsonl", Some(at(11, 55, 0)))],
            now,
        );
        assert!(report.files[0].stale);
        assert_eq!(report.status, ServiceStatus::Degraded);
    }

    #[test]
    fn file_never_read_is_stale() {
        let report = HealthReport::evaluate(true, vec![progress("dns.jsonl", None)], at(12, 0, 0));
        assert!(report.files[0].stale);
        assert!(!report.data_flowing);
    }

    #[test]
    fn no_files_means_no_data() {
        let report = HealthReport::evaluate(true, vec![], at(12, 0, 0));
        assert!(!report.data_flowing);
        assert_eq!(report.status, ServiceStatus::Degraded);
    }

    #[test]
    fn one_live_file_is_enough_even_if_collector_is_off() {
        let now = at(12, 0, 0);
        let report = HealthReport::evaluate(
            true,
            vec![
                progress("traffic.flows.jsonl", Some(at(11, 59, 59))),
                progress("dns.jsonl", None),
            ],
            now,
        );
        assert!(report.data_flowing);
        assert_eq!(report.status, ServiceStatus::Ok);
        assert!(report.files[1].stale);
    }

    #[test]
    fn database_down_is_degraded_even_with_data() {
        let now = at(12, 0, 0);
        let report = HealthReport::evaluate(false, vec![progress("alerts.jsonl", Some(now))], now);
        assert!(!report.database_ok);
        assert_eq!(report.status, ServiceStatus::Degraded);
    }
}
