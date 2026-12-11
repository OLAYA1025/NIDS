//! Reglas comunes a los listados de la API: rango de horas y paginación.

use chrono::{DateTime, TimeDelta, Utc};

/// Rango por defecto si no se pide otro: las últimas 24 h (el selector del
/// panel arranca en 24 h).
pub const DEFAULT_RANGE: TimeDelta = TimeDelta::hours(24);
/// Rango máximo: 1 año, lo que guardan los resúmenes por hora.
pub const MAX_RANGE: TimeDelta = TimeDelta::days(366);
/// Tamaño de página por defecto y máximo.
pub const DEFAULT_PAGE_SIZE: u32 = 50;
pub const MAX_PAGE_SIZE: u32 = 500;

/// Rango de horas `[from, to)`: incluye `from` y excluye `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

/// Un rango o una página que no tienen sentido. El texto va tal cual al
/// cliente en la respuesta 400.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidQuery(pub String);

impl std::fmt::Display for InvalidQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidQuery {}

impl TimeRange {
    /// Completa `from` y `to` opcionales: sin `to`, ahora; sin `from`, 24 h
    /// antes de `to`.
    pub fn resolve(
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<Self, InvalidQuery> {
        let to = to.unwrap_or(now);
        let from = from.unwrap_or(to - DEFAULT_RANGE);
        if from >= to {
            return Err(InvalidQuery("`from` debe ser anterior a `to`".into()));
        }
        if to - from > MAX_RANGE {
            return Err(InvalidQuery("el rango no puede pasar de 366 días".into()));
        }
        Ok(Self { from, to })
    }

    pub fn duration(&self) -> TimeDelta {
        self.to - self.from
    }
}

/// Página pedida. `page` empieza en 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    pub page: u32,
    pub page_size: u32,
}

impl PageRequest {
    pub fn resolve(page: Option<u32>, page_size: Option<u32>) -> Result<Self, InvalidQuery> {
        let page = page.unwrap_or(1);
        let page_size = page_size.unwrap_or(DEFAULT_PAGE_SIZE);
        if page == 0 {
            return Err(InvalidQuery("`page` empieza en 1".into()));
        }
        if page_size == 0 || page_size > MAX_PAGE_SIZE {
            return Err(InvalidQuery(format!(
                "`page_size` debe estar entre 1 y {MAX_PAGE_SIZE}"
            )));
        }
        Ok(Self { page, page_size })
    }

    /// Filas que hay que saltar (`OFFSET` en SQL).
    pub fn offset(&self) -> u64 {
        u64::from(self.page - 1) * u64::from(self.page_size)
    }

    pub fn limit(&self) -> u64 {
        u64::from(self.page_size)
    }
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: DEFAULT_PAGE_SIZE,
        }
    }
}

/// Una página de resultados y el total de filas que cumplen el filtro.
#[derive(Debug, Clone, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub page_size: u32,
    pub total: u64,
}

impl<T> Page<T> {
    /// Página sin elementos.
    pub fn empty(page: PageRequest) -> Self {
        Page {
            items: Vec::new(),
            page: page.page,
            page_size: page.page_size,
            total: 0,
        }
    }

    /// Convierte cada elemento sin tocar la paginación.
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            page: self.page,
            page_size: self.page_size,
            total: self.total,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0)
            .single()
            .unwrap_or_default()
    }

    #[test]
    fn empty_range_means_last_24_hours() {
        let r = TimeRange::resolve(None, None, now());
        assert_eq!(r.map(|r| (r.to, r.duration())), Ok((now(), DEFAULT_RANGE)));
    }

    #[test]
    fn reversed_range_is_rejected() {
        let r = TimeRange::resolve(Some(now()), Some(now() - TimeDelta::hours(1)), now());
        assert!(r.is_err());
    }

    #[test]
    fn too_long_range_is_rejected() {
        let r = TimeRange::resolve(Some(now() - TimeDelta::days(400)), None, now());
        assert!(r.is_err());
    }

    #[test]
    fn page_defaults_and_offset() {
        let p = PageRequest::resolve(Some(3), Some(20));
        assert_eq!(p.map(|p| (p.offset(), p.limit())), Ok((40, 20)));
        assert_eq!(PageRequest::resolve(None, None), Ok(PageRequest::default()));
    }

    #[test]
    fn page_zero_or_huge_page_size_is_rejected() {
        assert!(PageRequest::resolve(Some(0), None).is_err());
        assert!(PageRequest::resolve(None, Some(0)).is_err());
        assert!(PageRequest::resolve(None, Some(MAX_PAGE_SIZE + 1)).is_err());
    }
}
