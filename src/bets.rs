use std::collections::HashMap;

use schemars::JsonSchema;
use serde::Serialize;

use crate::{
    api::{Holder, Stats, Trade},
    text,
};

const NAME_CHARS: usize = 60;
const QUESTION_CHARS: usize = 200;
const DAY: i64 = 86400;

/// Everything one wallet traded on one outcome inside the window.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Bet {
    pub wallet: String,
    pub profile: String,
    /// Chosen by the account holder.
    pub name: String,
    pub question: String,
    /// Market slug.
    pub market: String,
    /// What was bought. Buying "No" bets against the question.
    pub outcome: String,
    /// Dollars paid.
    pub bought_usd: f64,
    /// Shares bought; each pays $1 if the outcome wins.
    pub shares: f64,
    pub avg_price: f64,
    /// Dollars from selling the same outcome in the window.
    pub sold_usd: f64,
    /// Trades this adds up.
    pub fills: u32,
    pub first: String,
    pub last: String,
    /// Null when the lookup failed or the wallet has no profile.
    pub account: Option<Account>,
    #[serde(skip)]
    pub first_at: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Account {
    pub joined: Option<String>,
    /// Account age in days: when it first bet in the window (`bets`), or now (`holders`).
    pub age_days: Option<i64>,
    /// Distinct markets it ever traded.
    pub markets_traded: Option<u64>,
    /// All-time profit in dollars, open positions included.
    pub profit_usd: Option<f64>,
}

impl Account {
    pub fn new(stats: &Stats, at: i64) -> Self {
        Self {
            joined: stats.join_date.map(text::time),
            age_days: stats.join_date.map(|j| (at - j).max(0) / DAY),
            markets_traded: stats.trades,
            profit_usd: stats.all_time_pnl.as_ref().and_then(|p| p.position_pnl).map(f64::round),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Position {
    pub wallet: String,
    pub profile: String,
    /// Chosen by the account holder.
    pub name: String,
    pub shares: f64,
    pub avg_price: Option<f64>,
    pub cost_usd: Option<f64>,
    pub value_usd: Option<f64>,
    /// Profit on this position, sold shares included.
    pub profit_usd: Option<f64>,
    /// Null when the lookup failed or the wallet has no profile.
    pub account: Option<Account>,
}

impl From<&Holder> for Position {
    fn from(h: &Holder) -> Self {
        Self {
            profile: profile(&h.proxy_wallet),
            wallet: h.proxy_wallet.clone(),
            name: text::clip(&h.name, NAME_CHARS),
            shares: h.amount.round(),
            avg_price: h.avg_price,
            cost_usd: h.entry_cost_usdc.map(f64::round),
            value_usd: h.current_value.map(f64::round),
            profit_usd: h.total_pnl.map(f64::round),
            account: None,
        }
    }
}

/// Adds fills up per wallet, market and outcome and keeps bets of `min_usd` or more, biggest first.
pub fn add_up<'a>(trades: impl Iterator<Item = &'a Trade>, min_usd: f64) -> Vec<Bet> {
    #[derive(Default)]
    struct Sum {
        bought: f64,
        shares: f64,
        sold: f64,
        fills: u32,
        first: Option<i64>,
        last: i64,
    }
    let mut sums: HashMap<(&str, &str, &str), (&Trade, Sum)> = HashMap::new();
    for trade in trades {
        let (_, sum) =
            sums.entry((&trade.proxy_wallet, &trade.slug, &trade.outcome)).or_insert_with(|| (trade, Sum::default()));
        let usd = trade.size * trade.price;
        sum.fills += 1;
        if trade.side == "BUY" {
            sum.bought += usd;
            sum.shares += trade.size;
            sum.first = Some(sum.first.map_or(trade.timestamp, |f| f.min(trade.timestamp)));
            sum.last = sum.last.max(trade.timestamp);
        } else {
            sum.sold += usd;
        }
    }
    let mut bets: Vec<Bet> = sums
        .into_values()
        .filter(|(_, sum)| sum.bought >= min_usd)
        .filter_map(|(trade, sum)| {
            let first_at = sum.first?;
            Some(Bet {
                wallet: trade.proxy_wallet.clone(),
                profile: profile(&trade.proxy_wallet),
                name: text::clip(&trade.name, NAME_CHARS),
                question: text::clip(&trade.title, QUESTION_CHARS),
                market: trade.slug.clone(),
                outcome: trade.outcome.clone(),
                bought_usd: sum.bought.round(),
                shares: sum.shares.round(),
                avg_price: (sum.bought / sum.shares * 1e4).round() / 1e4,
                sold_usd: sum.sold.round(),
                fills: sum.fills,
                first: text::time(first_at),
                last: text::time(sum.last),
                account: None,
                first_at,
            })
        })
        .collect();
    bets.sort_by(|a, b| b.bought_usd.total_cmp(&a.bought_usd).then_with(|| a.wallet.cmp(&b.wallet)));
    bets
}

fn profile(wallet: &str) -> String {
    format!("https://polymarket.com/profile/{wallet}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trade(wallet: &str, side: &str, outcome: &str, size: f64, timestamp: i64) -> Trade {
        Trade {
            proxy_wallet: wallet.into(),
            side: side.into(),
            size,
            price: 0.5,
            timestamp,
            slug: "m".into(),
            title: "M?".into(),
            event_slug: "e".into(),
            outcome: outcome.into(),
            name: String::new(),
        }
    }

    #[test]
    fn adds_split_fills() {
        let trades = [
            trade("a", "BUY", "Yes", 1200.0, 30),
            trade("a", "BUY", "Yes", 1000.0, 10),
            trade("a", "SELL", "Yes", 400.0, 5),
            trade("a", "BUY", "No", 1000.0, 20),
            trade("b", "SELL", "Yes", 9000.0, 20),
            trade("c", "BUY", "Yes", 4000.0, 20),
        ];
        let bets = add_up(trades.iter(), 1000.0);
        let found: Vec<_> = bets.iter().map(|b| (b.wallet.as_str(), b.bought_usd, b.sold_usd, b.fills)).collect();
        assert_eq!(found, [("c", 2000.0, 0.0, 1), ("a", 1100.0, 200.0, 3)]);
        assert_eq!((bets[1].first_at, bets[1].last.as_str()), (10, "1970-01-01T00:00:30Z"));
    }

    #[test]
    fn ages_at_the_bet() {
        let stats = Stats { join_date: Some(DAY), trades: Some(1), all_time_pnl: None };
        assert_eq!(Account::new(&stats, 4 * DAY - 1).age_days, Some(2));
        assert_eq!(Account::new(&stats, 0).age_days, Some(0));
    }
}
