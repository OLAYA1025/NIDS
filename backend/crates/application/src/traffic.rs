//! Casos de uso del tráfico: la serie con picos y los "top" de hosts y de
//! conversaciones.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use nids_domain::query::{Page, PageRequest, TimeRange};
use nids_domain::traffic::{
    ConversationTraffic, HostTraffic, MAX_SERIES_POINTS, Series, Step, TotalRow, build_series,
    series_len,
};

use crate::ports::Clock;
use crate::{AppError, PortError};

/// Lectura de los resúmenes de tráfico (puerto de salida).
#[async_trait]
pub trait TrafficReader: Send + Sync {
    /// Filas de `traffic_total` con `bucket` en `[from, to)`. Solo los
    /// intervalos con datos; los huecos los rellena el caso de uso.
    async fn totals(
        &self,
        step: Step,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<BTreeMap<DateTime<Utc>, TotalRow>, PortError>;

    /// Hosts de la LAN ordenados por bytes totales, de más a menos.
    async fn top_hosts(
        &self,
        step: Step,
        range: &TimeRange,
        page: PageRequest,
    ) -> Result<Page<HostTraffic>, PortError>;

    /// Parejas cliente -> servidor ordenadas por bytes, de más a menos. Si
    /// `ips` no está vacío, solo las que tienen uno de esos extremos.
    async fn top_conversations(
        &self,
        step: Step,
        range: &TimeRange,
        ips: &[IpAddr],
        page: PageRequest,
    ) -> Result<Page<ConversationTraffic>, PortError>;
}

/// Parámetros comunes, tal como llegan.
#[derive(Debug, Clone, Copy, Default)]
pub struct TrafficQuery {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub step: Option<Step>,
    pub page: Option<u32>,
    pub page_size: Option<u32>,
}

pub struct TrafficService {
    reader: Arc<dyn TrafficReader>,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for TrafficService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrafficService").finish_non_exhaustive()
    }
}

impl TrafficService {
    pub fn new(reader: Arc<dyn TrafficReader>, clock: Arc<dyn Clock>) -> Self {
        Self { reader, clock }
    }

    fn range(&self, q: &TrafficQuery) -> Result<(TimeRange, Step), AppError> {
        let range = TimeRange::resolve(q.from, q.to, self.clock.now())?;
        let step = q.step.unwrap_or_else(|| Step::for_range(range.duration()));
        Ok((range, step))
    }

    /// `GET /traffic/series`.
    pub async fn series(&self, q: TrafficQuery) -> Result<Series, AppError> {
        let (range, step) = self.range(&q)?;
        let points = series_len(step, range.from, range.to);
        if points > i64::try_from(MAX_SERIES_POINTS).unwrap_or(i64::MAX) {
            return Err(AppError::Invalid(format!(
                "la serie tendría {points} puntos (máximo {MAX_SERIES_POINTS}); usa step=hour \
                 o un rango más corto"
            )));
        }
        let from = step.floor(range.from);
        let data = self.reader.totals(step, from, range.to).await?;
        Ok(build_series(step, range.from, range.to, &data))
    }

    /// `GET /traffic/top-hosts`.
    pub async fn top_hosts(&self, q: TrafficQuery) -> Result<Page<HostTraffic>, AppError> {
        let (range, step) = self.range(&q)?;
        let page = PageRequest::resolve(q.page, q.page_size)?;
        Ok(self.reader.top_hosts(step, &range, page).await?)
    }

    /// `GET /traffic/top-conversations`.
    pub async fn top_conversations(
        &self,
        q: TrafficQuery,
    ) -> Result<Page<ConversationTraffic>, AppError> {
        let (range, step) = self.range(&q)?;
        let page = PageRequest::resolve(q.page, q.page_size)?;
        Ok(self
            .reader
            .top_conversations(step, &range, &[], page)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeDelta, TimeZone};
    use nids_domain::traffic::Volume;
    use std::sync::Mutex;

    struct Fixed;
    impl Clock for Fixed {
        fn now(&self) -> DateTime<Utc> {
            Utc.with_ymd_and_hms(2026, 12, 3, 12, 0, 0)
                .single()
                .unwrap_or_default()
        }
    }

    /// Lo que se pidió al lector: paso, desde y hasta.
    type Asked = (Step, DateTime<Utc>, DateTime<Utc>);

    #[derive(Default)]
    struct Recorder {
        asked: Mutex<Vec<Asked>>,
    }

    #[async_trait]
    impl TrafficReader for Recorder {
        async fn totals(
            &self,
            step: Step,
            from: DateTime<Utc>,
            to: DateTime<Utc>,
        ) -> Result<BTreeMap<DateTime<Utc>, TotalRow>, PortError> {
            if let Ok(mut a) = self.asked.lock() {
                a.push((step, from, to));
            }
            let mut m = BTreeMap::new();
            m.insert(
                from,
                TotalRow {
                    volume: Volume {
                        up_bytes: 5,
                        ..Volume::default()
                    },
                    flows: 1,
                },
            );
            Ok(m)
        }
        async fn top_hosts(
            &self,
            step: Step,
            r: &TimeRange,
            p: PageRequest,
        ) -> Result<Page<HostTraffic>, PortError> {
            if let Ok(mut a) = self.asked.lock() {
                a.push((step, r.from, r.to));
            }
            Ok(Page {
                items: vec![],
                page: p.page,
                page_size: p.page_size,
                total: 0,
            })
        }
        async fn top_conversations(
            &self,
            _: Step,
            _: &TimeRange,
            _: &[IpAddr],
            p: PageRequest,
        ) -> Result<Page<ConversationTraffic>, PortError> {
            Ok(Page {
                items: vec![],
                page: p.page,
                page_size: p.page_size,
                total: 0,
            })
        }
    }

    fn service(r: Arc<Recorder>) -> TrafficService {
        TrafficService::new(r, Arc::new(Fixed))
    }

    #[tokio::test]
    async fn default_series_is_last_24h_by_minute() {
        let r = Arc::new(Recorder::default());
        let s = service(r.clone()).series(TrafficQuery::default()).await;
        let s = s.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.step, Step::Minute);
        assert_eq!(s.points.len(), 24 * 60);
        assert_eq!(s.points[0].volume.up_bytes, 5);
    }

    #[tokio::test]
    async fn long_ranges_use_hours_by_default() {
        let r = Arc::new(Recorder::default());
        let now = Fixed.now();
        let q = TrafficQuery {
            from: Some(now - TimeDelta::days(30)),
            to: Some(now),
            ..TrafficQuery::default()
        };
        let _ = service(r.clone()).top_hosts(q).await;
        let asked = r.asked.lock().map(|a| a.clone()).unwrap_or_default();
        assert_eq!(asked[0].0, Step::Hour);
    }

    #[tokio::test]
    async fn too_many_points_is_a_clear_error() {
        let now = Fixed.now();
        let q = TrafficQuery {
            from: Some(now - TimeDelta::days(30)),
            to: Some(now),
            step: Some(Step::Minute),
            ..TrafficQuery::default()
        };
        let err = service(Arc::default()).series(q).await;
        assert!(matches!(err, Err(AppError::Invalid(m)) if m.contains("step=hour")));
    }
}
