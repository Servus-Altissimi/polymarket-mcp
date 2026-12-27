use std::cmp::Ordering;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    api::{Clarification, Event, Market},
    text,
};

const TITLE_CHARS: usize = 200;
const RULES_CHARS: usize = 3000;
const CLARIFICATION_CHARS: usize = 1500;
const MAX_CLARIFICATIONS: usize = 5;
// Above this many markets, rules that differ per market would swamp the output.
const MAX_OWN_RULES: usize = 5;
const PREVIEW_MARKETS: usize = 5;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MarketSort {
    /// Highest price of the first outcome first: the favourites.
    #[default]
    Price,
    /// Most shares traded first.
    Volume,
    /// Earliest end date first.
    End,
}

/// An event: one question, or a group of related yes/no markets. Text is written by market creators.
#[derive(Debug, Serialize, JsonSchema)]
pub struct EventOut {
    pub title: String,
    /// Pass this to `events` or `bets`.
    pub slug: String,
    pub url: String,
    pub closed: bool,
    /// Scheduled end (RFC 3339 UTC).
    pub ends: Option<String>,
    /// All-time volume in shares, not dollars: a share costs its price, so dollars paid are lower.
    pub volume_shares: Option<f64>,
    pub volume_24h_shares: Option<f64>,
    pub tags: Vec<String>,
    /// How the event settles, at most 3000 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// Official notes added to the rules later.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clarifications: Vec<Note>,
    /// Markets that match, before `limit`.
    pub markets_matched: usize,
    pub markets: Vec<MarketOut>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Note {
    pub published: Option<String>,
    pub text: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MarketOut {
    pub question: String,
    /// Pass this to `history` or `holders`.
    pub slug: String,
    pub closed: bool,
    pub ends: Option<String>,
    /// Each outcome with its price, 0 to 1. The price is the implied chance; on a settled market 1 won.
    pub outcomes: Vec<Outcome>,
    /// Moves of the first outcome's price; 0.05 is five points up.
    pub change_24h: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_1h: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_1w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_1m: Option<f64>,
    /// Best price someone will buy the first outcome at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bid: Option<f64>,
    /// Best price someone will sell the first outcome at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<f64>,
    pub volume_shares: Option<f64>,
    pub volume_24h_shares: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<String>,
    /// Settlement state, for example "proposed", "disputed" or "resolved".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    /// This market's rules, when they differ from the event's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    /// The rules differ from the event's but were left out; ask for this market alone to read them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own_rules: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Outcome {
    pub name: String,
    pub price: Option<f64>,
}

/// Which of an event's markets to show.
#[derive(Default)]
pub struct Pick<'a> {
    pub slug: Option<&'a str>,
    pub text: &'a str,
    pub sort: MarketSort,
    pub limit: usize,
}

/// The short form for lists: a few leading markets and no rules.
pub fn preview(event: &Event) -> EventOut {
    let mut markets = pick(event, &Pick::default());
    if !event.closed {
        markets.retain(|m| !m.closed);
    }
    let matched = markets.len();
    markets.truncate(PREVIEW_MARKETS);
    outline(event, matched, markets.into_iter().map(market).collect())
}

/// The full form: rules, clarifications and every price move.
pub fn detail(event: &Event, choice: &Pick, notes: &[Clarification]) -> EventOut {
    let mut markets = pick(event, choice);
    let matched = markets.len();
    markets.truncate(choice.limit);
    let few = markets.len() <= MAX_OWN_RULES;
    let shared = event.description.as_deref().unwrap_or_default().trim();
    let markets = markets
        .into_iter()
        .map(|m| {
            let own = m.description.as_deref().map(str::trim).filter(|d| !d.is_empty() && *d != shared);
            MarketOut {
                change_1h: m.one_hour_price_change,
                change_1w: m.one_week_price_change,
                change_1m: m.one_month_price_change,
                bid: m.best_bid.filter(|_| !m.closed),
                ask: m.best_ask.filter(|_| !m.closed),
                closed_at: m.closed_time.as_deref().map(text::date),
                resolution: m.uma_resolution_status.clone(),
                rules: own.filter(|_| few).map(|d| text::clip(d, RULES_CHARS)),
                own_rules: own.is_some() && !few,
                ..market(m)
            }
        })
        .collect();
    let mut clarifications: Vec<Note> = Vec::new();
    for note in notes.iter().filter(|n| n.event_id.is_some_and(|id| id.to_string() == event.id)) {
        let text = text::clip(&note.content, CLARIFICATION_CHARS);
        // One note is published once per market it covers.
        if clarifications.len() < MAX_CLARIFICATIONS && !clarifications.iter().any(|c| c.text == text) {
            clarifications.push(Note { published: note.created_at.as_deref().map(text::date), text });
        }
    }
    EventOut {
        rules: (!shared.is_empty()).then(|| text::clip(shared, RULES_CHARS)),
        clarifications,
        ..outline(event, matched, markets)
    }
}

fn pick<'a>(event: &'a Event, choice: &Pick) -> Vec<&'a Market> {
    let words: Vec<String> = choice.text.split_whitespace().map(str::to_lowercase).collect();
    let mut markets: Vec<&Market> = event
        .markets
        .iter()
        // Inactive markets are placeholders such as "Person Q".
        .filter(|m| m.active != Some(false))
        .filter(|m| choice.slug.is_none_or(|s| m.slug == s))
        .filter(|m| {
            let haystack =
                format!("{} {}", m.question, m.group_item_title.as_deref().unwrap_or_default()).to_lowercase();
            words.iter().all(|w| haystack.contains(w))
        })
        .collect();
    markets.sort_by(|a, b| {
        a.closed.cmp(&b.closed).then_with(|| match choice.sort {
            MarketSort::Price => descending(a.prices().first(), b.prices().first()),
            MarketSort::Volume => descending(a.volume().as_ref(), b.volume().as_ref()),
            MarketSort::End => a.end_date.cmp(&b.end_date),
        })
    });
    markets
}

fn descending(a: Option<&f64>, b: Option<&f64>) -> Ordering {
    b.unwrap_or(&-1.0).total_cmp(a.unwrap_or(&-1.0))
}

fn outline(event: &Event, markets_matched: usize, markets: Vec<MarketOut>) -> EventOut {
    EventOut {
        title: text::clip(&event.title, TITLE_CHARS),
        slug: event.slug.clone(),
        url: link(&event.slug),
        closed: event.closed,
        ends: event.end_date.as_deref().map(text::date),
        volume_shares: event.volume.map(f64::round),
        volume_24h_shares: event.volume24hr.map(f64::round),
        tags: event.tags.iter().map(|t| t.slug.clone()).collect(),
        rules: None,
        clarifications: Vec::new(),
        markets_matched,
        markets,
    }
}

fn market(m: &Market) -> MarketOut {
    let prices = m.prices();
    MarketOut {
        question: text::clip(&m.question, TITLE_CHARS),
        slug: m.slug.clone(),
        closed: m.closed,
        ends: m.end_date.as_deref().map(text::date),
        outcomes: m
            .outcomes()
            .into_iter()
            .enumerate()
            .map(|(i, name)| Outcome { name, price: prices.get(i).copied() })
            .collect(),
        change_24h: m.one_day_price_change,
        change_1h: None,
        change_1w: None,
        change_1m: None,
        bid: None,
        ask: None,
        volume_shares: m.volume().map(f64::round),
        volume_24h_shares: m.volume24hr.map(f64::round),
        closed_at: None,
        resolution: None,
        rules: None,
        own_rules: false,
    }
}

fn link(slug: &str) -> String {
    format!("https://polymarket.com/event/{slug}")
}
