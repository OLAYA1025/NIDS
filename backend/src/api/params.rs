//! Parámetros comunes de los listados: página y rango de horas.

use axum::extract::{FromRequest, FromRequestParts};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::error::ApiError;

pub const DEFAULT_PAGE_SIZE: u32 = 50;
pub const MAX_PAGE_SIZE: u32 = 500;

/// Como los de axum, pero con los errores en el formato de la API.
#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(ApiError))]
pub struct Query<T>(pub T);

#[derive(FromRequestParts)]
#[from_request(via(axum::extract::Path), rejection(ApiError))]
pub struct Path<T>(pub T);

#[derive(FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub struct Json<T>(pub T);

#[derive(Clone, Copy)]
pub struct PageRequest {
    page: u32,
    page_size: u32,
}

impl PageRequest {
    pub fn new(page: Option<u32>, page_size: Option<u32>) -> Result<Self, ApiError> {
        let page = page.unwrap_or(1);
        let page_size = page_size.unwrap_or(DEFAULT_PAGE_SIZE);
        if page == 0 {
            return Err(ApiError::Invalid("page empieza en 1".into()));
        }
        if !(1..=MAX_PAGE_SIZE).contains(&page_size) {
            return Err(ApiError::Invalid(format!(
                "page_size va de 1 a {MAX_PAGE_SIZE}"
            )));
        }
        Ok(Self { page, page_size })
    }

    pub fn limit(self) -> i64 {
        self.page_size.into()
    }

    pub fn offset(self) -> i64 {
        i64::from(self.page - 1) * i64::from(self.page_size)
    }

    /// La página que toca de una lista entera.
    pub fn cut<T>(self, items: Vec<T>) -> Page<T> {
        let total = items.len() as i64;
        let (skip, take) = (self.offset() as usize, self.page_size as usize);
        self.of(items.into_iter().skip(skip).take(take).collect(), total)
    }

    pub fn of<T>(self, items: Vec<T>, total: i64) -> Page<T> {
        Page {
            items,
            page: self.page,
            page_size: self.page_size,
            total,
        }
    }
}

#[derive(Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RangeFilter {
    /// Desde esta hora, incluida (ISO 8601).
    pub from: Option<DateTime<Utc>>,
    /// Hasta esta hora, sin incluirla (ISO 8601).
    pub to: Option<DateTime<Utc>>,
    /// Empieza en 1.
    #[param(minimum = 1, default = 1)]
    pub page: Option<u32>,
    #[param(minimum = 1, maximum = 500, default = 50)]
    pub page_size: Option<u32>,
}

#[derive(Serialize, ToSchema)]
pub struct Page<T> {
    items: Vec<T>,
    /// Página devuelta; la primera es la 1.
    page: u32,
    page_size: u32,
    /// Elementos que hay en total, sumando todas las páginas.
    total: i64,
}

impl<T> Page<T> {
    pub fn map<U>(self, change: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(change).collect(),
            page: self.page,
            page_size: self.page_size,
            total: self.total,
        }
    }
}

pub fn check_range(from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>>) -> Result<(), ApiError> {
    match (from, to) {
        (Some(from), Some(to)) if from > to => {
            Err(ApiError::Invalid("from es posterior a to".into()))
        }
        _ => Ok(()),
    }
}
