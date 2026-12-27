//! Upstream URLs and response shapes.

use reqwest::Url;
use serde::{Deserialize, de::DeserializeOwned};

use crate::{Error, Fetch};

pub const GAMMA: &str = "https://gamma-api.polymarket.com";
pub const DATA: &str = "https://data-api.polymarket.com/v2";

/// Builds a request URL from a fixed base and encoded parameters.
pub fn url<'a>(base: &str, path: &str, params: impl IntoIterator<Item = (&'a str, String)>) -> String {
    let mut url = Url::parse(&format!("{base}{path}")).expect("base and path are constants");
    for (key, value) in params {
        url.query_pairs_mut().append_pair(key, &value);
    }
    url.into()
}

pub async fn read<T: DeserializeOwned>(fetch: &impl Fetch, url: &str) -> Result<T, Error> {
    let body = fetch.get(url).await?;
    serde_json::from_str(&body).map_err(|e| Error::Parse(e.to_string()))
}

#[derive(Debug, Deserialize)]
pub struct Events {
    // Search leaves the key out when nothing matches.
    #[serde(default)]
    pub events: Vec<Event>,
    pub pagination: Option<SearchPage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub has_more: bool,
    pub total_results: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub slug: String,
    #[serde(default)]
    pub title: String,
    pub description: Option<String>,
    pub end_date: Option<String>,
    #[serde(default)]
    pub closed: bool,
    pub volume: Option<f64>,
    pub volume24hr: Option<f64>,
    #[serde(default)]
    pub markets: Vec<Market>,
    #[serde(default)]
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tag {
    pub slug: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Market {
    pub slug: String,
    #[serde(default)]
    pub question: String,
    pub condition_id: Option<String>,
    pub description: Option<String>,
    pub end_date: Option<String>,
    pub closed_time: Option<String>,
    pub uma_resolution_status: Option<String>,
    pub group_item_title: Option<String>,
    // These three are JSON arrays written into strings.
    outcomes: Option<String>,
    outcome_prices: Option<String>,
    clob_token_ids: Option<String>,
    volume: Option<String>,
    pub volume24hr: Option<f64>,
    pub active: Option<bool>,
    #[serde(default)]
    pub closed: bool,
    pub best_bid: Option<f64>,
    pub best_ask: Option<f64>,
    pub one_hour_price_change: Option<f64>,
    pub one_day_price_change: Option<f64>,
    pub one_week_price_change: Option<f64>,
    pub one_month_price_change: Option<f64>,
}

impl Market {
    pub fn outcomes(&self) -> Vec<String> {
        strings(&self.outcomes)
    }

    /// Prices in outcome order; empty for a market that never priced.
    pub fn prices(&self) -> Vec<f64> {
        strings(&self.outcome_prices).iter().map(|p| p.parse().ok()).collect::<Option<_>>().unwrap_or_default()
    }

    pub fn tokens(&self) -> Vec<String> {
        strings(&self.clob_token_ids)
    }

    pub fn volume(&self) -> Option<f64> {
        self.volume.as_deref()?.parse().ok()
    }
}

fn strings(raw: &Option<String>) -> Vec<String> {
    raw.as_deref().and_then(|r| serde_json::from_str(r).ok()).unwrap_or_default()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clarification {
    pub event_id: Option<u64>,
    pub created_at: Option<String>,
    #[serde(default)]
    pub content: String,
}

/// The envelope every Data API v2 route answers with.
#[derive(Debug, Deserialize)]
pub struct Page<T> {
    pub data: T,
    pub pagination: Option<Cursor>,
}

#[derive(Debug, Deserialize)]
pub struct Cursor {
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Tick {
    pub timestamp: i64,
    pub price: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Trade {
    pub proxy_wallet: String,
    pub side: String,
    pub size: f64,
    pub price: f64,
    pub timestamp: i64,
    pub slug: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub event_slug: String,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub struct HolderGroup {
    pub holders: Vec<Holder>,
}

#[derive(Debug, Deserialize)]
pub struct Holder {
    pub proxy_wallet: String,
    #[serde(default)]
    pub name: String,
    pub outcome_index: usize,
    pub amount: f64,
    pub avg_price: Option<f64>,
    pub entry_cost_usdc: Option<f64>,
    pub current_value: Option<f64>,
    pub total_pnl: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Stats {
    pub join_date: Option<i64>,
    pub trades: Option<u64>,
    pub all_time_pnl: Option<Pnl>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pnl {
    pub position_pnl: Option<f64>,
}

#[derive(Debug, Deserialize)]
pub struct Freshness {
    pub serving: Serving,
}

#[derive(Debug, Deserialize)]
pub struct Serving {
    pub lag_seconds: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_parameters() {
        let built = url(GAMMA, "/public-search", [("q", "a&b c".to_string())]);
        assert_eq!(built, "https://gamma-api.polymarket.com/public-search?q=a%26b+c");
        assert_eq!(url(DATA, "/status", []), "https://data-api.polymarket.com/v2/status");
    }

    #[test]
    fn reads_lists_in_strings() {
        let market: Market = serde_json::from_str(
            r#"{"slug": "a", "outcomes": "[\"Yes\", \"No\"]", "outcomePrices": "[\"0.12\", \"0.88\"]", "volume": "7.5"}"#,
        )
        .unwrap();
        assert_eq!(market.outcomes(), ["Yes", "No"]);
        assert_eq!(market.prices(), [0.12, 0.88]);
        assert!(market.tokens().is_empty());
        assert_eq!(market.volume(), Some(7.5));
    }
}
