use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{api::Tick, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Window {
    #[serde(rename = "1h")]
    Hour,
    #[serde(rename = "6h")]
    SixHours,
    #[serde(rename = "1d")]
    Day,
    #[serde(rename = "1w")]
    Week,
    #[serde(rename = "1m")]
    Month,
    /// The market's whole life.
    #[serde(rename = "max")]
    Max,
}

impl Window {
    pub fn code(self) -> &'static str {
        match self {
            Window::Hour => "1h",
            Window::SixHours => "6h",
            Window::Day => "1d",
            Window::Week => "1w",
            Window::Month => "1m",
            Window::Max => "max",
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Series {
    pub first: Point,
    pub last: Point,
    /// Last price minus first price.
    pub change: f64,
    /// Extremes of the full series, also when thinning dropped them from `points`.
    pub high: Point,
    pub low: Point,
    /// Oldest first, thinned evenly to the number asked for.
    pub points: Vec<Point>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Point {
    /// RFC 3339 UTC.
    pub time: String,
    /// 0 to 1.
    pub price: f64,
}

impl From<&Tick> for Point {
    fn from(tick: &Tick) -> Self {
        Point { time: text::time(tick.timestamp), price: tick.price }
    }
}

/// Sums up `ticks`, oldest first, keeping at most `keep` (2 or more) points. None when there are no ticks.
pub fn series(ticks: &[Tick], keep: usize) -> Option<Series> {
    let (first, last) = (ticks.first()?, ticks.last()?);
    let high = ticks.iter().max_by(|a, b| a.price.total_cmp(&b.price))?;
    let low = ticks.iter().min_by(|a, b| a.price.total_cmp(&b.price))?;
    let points = if ticks.len() <= keep {
        ticks.iter().map(Point::from).collect()
    } else {
        (0..keep).map(|i| Point::from(&ticks[i * (ticks.len() - 1) / (keep - 1)])).collect()
    };
    Some(Series {
        first: first.into(),
        last: last.into(),
        // Prices have at most four decimals; this drops float noise.
        change: ((last.price - first.price) * 1e4).round() / 1e4,
        high: high.into(),
        low: low.into(),
        points,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks(prices: &[f64]) -> Vec<Tick> {
        prices.iter().enumerate().map(|(i, &price)| Tick { timestamp: i as i64, price }).collect()
    }

    #[test]
    fn keeps_ends_and_spike() {
        let mut prices = vec![0.1; 100];
        prices[41] = 0.9;
        prices[99] = 0.3;
        let series = series(&ticks(&prices), 5).unwrap();
        assert_eq!(series.points.len(), 5);
        assert_eq!(series.points[0].time, "1970-01-01T00:00:00Z");
        assert_eq!(series.points[4].time, "1970-01-01T00:01:39Z");
        assert_eq!((series.high.price, series.high.time.as_str()), (0.9, "1970-01-01T00:00:41Z"));
        assert_eq!(series.change, 0.2);
    }

    #[test]
    fn handles_short_series() {
        assert!(series(&[], 2).is_none());
        let one = series(&ticks(&[0.5]), 2).unwrap();
        assert_eq!((one.points.len(), one.change), (1, 0.0));
    }
}
