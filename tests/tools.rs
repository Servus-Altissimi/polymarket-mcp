//! Drives the real server through an in-process client over a duplex pipe,
//! with the network replaced by a fake that serves fixtures. No network.

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use polymarket::{Error, Fetch, Server};
use rmcp::{
    ClientHandler, RoleClient, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResult, NumberOrString, ProgressNotificationParam, ProgressToken,
        RequestParamsMeta,
    },
    service::{NotificationContext, RunningService},
};
use serde_json::{Value, json};

const SEARCH: &str = include_str!("fixtures/search.json");
const EVENTS: &str = include_str!("fixtures/events.json");
const MARKETS: &str = include_str!("fixtures/markets.json");
const HISTORY: &str = include_str!("fixtures/history.json");
const HOLDERS: &str = include_str!("fixtures/holders.json");
const STATS: &str = include_str!("fixtures/stats.json");
const NOTES: &str = include_str!("fixtures/clarifications.json");
const STATUS: &str = include_str!("fixtures/status.json");

const LIGHTHOUSE: &str = "harbor-lighthouse-opens-by";
const DECEMBER: &str = "harbor-lighthouse-opens-by-december-31";
const YES: &str = "10425576526724718633702968772631648884010854126827283208658963733290466760155";
const NO: &str = "83038756789407323344208351908561635960527483807928623856547796448524377422724";
const DAY: i64 = 86400;

// Every advertised tool must have a test below; the registration test checks this list.
const TESTED: [&str; 7] = ["bets", "events", "history", "holders", "search", "status", "top"];

/// Answers with the first route whose needle occurs in the URL, records every
/// URL, and fails any request it has no route for.
#[derive(Clone)]
struct Fake {
    routes: Arc<Vec<(String, Result<String, Error>)>>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    fn new<B: Into<String>>(routes: Vec<(&str, Result<B, Error>)>) -> Self {
        let routes = routes.into_iter().map(|(needle, body)| (needle.to_string(), body.map(Into::into))).collect();
        Self { routes: Arc::new(routes), seen: Arc::default() }
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

impl Fetch for Fake {
    async fn get(&self, url: &str) -> Result<String, Error> {
        self.seen.lock().unwrap().push(url.to_string());
        let route = self.routes.iter().find(|(needle, _)| url.contains(needle.as_str()));
        route.ok_or_else(|| Error::Transport(format!("fake has no route for {url}")))?.1.clone()
    }
}

/// One progress notification: (progress, total).
type Step = (f64, Option<f64>);

#[derive(Clone, Default)]
struct Recorder {
    progress: Arc<Mutex<Vec<Step>>>,
}

impl ClientHandler for Recorder {
    async fn on_progress(&self, params: ProgressNotificationParam, _context: NotificationContext<RoleClient>) {
        self.progress.lock().unwrap().push((params.progress, params.total));
    }
}

type Client = RunningService<RoleClient, Recorder>;

async fn connect(fake: &Fake) -> (Client, Recorder) {
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    let server = Server::new(fake.clone());
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    let recorder = Recorder::default();
    let client = recorder.clone().serve(client_io).await.expect("client connects");
    (client, recorder)
}

fn params(name: &'static str, args: Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().expect("object args").clone())
}

/// Calls a tool and checks any structured result against the tool's outputSchema,
/// as a strict client such as Claude Code does.
async fn call(client: &Client, name: &'static str, args: Value) -> CallToolResult {
    let result = client.call_tool(params(name, args)).await.expect("tool call answers");
    if let Some(content) = &result.structured_content {
        let tools = client.list_all_tools().await.unwrap();
        let tool = tools.iter().find(|t| t.name == name).unwrap();
        let schema = Value::Object((**tool.output_schema.as_ref().expect("output schema")).clone());
        if let Err(e) = conforms(content, &schema, &schema, "$") {
            panic!("{name} output breaks its outputSchema: {e}");
        }
    }
    result
}

fn text(result: &CallToolResult) -> String {
    result.content.iter().filter_map(|c| c.as_text()).map(|t| t.text.as_str()).collect()
}

fn data(result: &CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{}", text(result));
    result.structured_content.clone().expect("structured content")
}

/// The subset of JSON Schema that schemars emits: $ref, anyOf/oneOf/allOf, type,
/// const, required, properties, additionalProperties and items.
fn conforms(value: &Value, schema: &Value, root: &Value, path: &str) -> Result<(), String> {
    if let Some(name) = schema["$ref"].as_str().and_then(|r| r.strip_prefix("#/$defs/")) {
        return conforms(value, &root["$defs"][name], root, path);
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = schema[key].as_array()
            && !branches.iter().any(|b| conforms(value, b, root, path).is_ok())
        {
            return Err(format!("{path}: matches no {key} branch: {value}"));
        }
    }
    for branch in schema["allOf"].as_array().into_iter().flatten() {
        conforms(value, branch, root, path)?;
    }
    if let Some(expected) = schema.get("const")
        && expected != value
    {
        return Err(format!("{path}: {value} is not {expected}"));
    }
    let types: Vec<&str> = match &schema["type"] {
        Value::String(t) => vec![t.as_str()],
        Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    if !types.is_empty() && !types.iter().any(|t| *t == kind || (*t == "number" && kind == "integer")) {
        return Err(format!("{path}: {kind} where the schema says {types:?}"));
    }
    if let Value::Object(fields) = value {
        for key in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !fields.contains_key(key) {
                return Err(format!("{path}: missing required {key:?}"));
            }
        }
        for (key, field) in fields {
            let at = format!("{path}.{key}");
            match (schema["properties"].get(key), &schema["additionalProperties"]) {
                (Some(property), _) => conforms(field, property, root, &at)?,
                (None, Value::Bool(false)) => return Err(format!("{at}: not in the schema")),
                (None, extra @ Value::Object(_)) => conforms(field, extra, root, &at)?,
                (None, _) => {}
            }
        }
    }
    if let (Value::Array(items), Some(item_schema)) = (value, schema.get("items")) {
        for (i, item) in items.iter().enumerate() {
            conforms(item, item_schema, root, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

fn idle() -> Fake {
    Fake::new::<String>(vec![])
}

#[tokio::test]
async fn registration() {
    let (client, _) = connect(&idle()).await;
    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(names, TESTED);
    for tool in &tools {
        let hints = tool.annotations.as_ref().expect("annotations");
        assert_eq!(hints.read_only_hint, Some(true), "{}", tool.name);
        assert_eq!(hints.open_world_hint, Some(true), "{}", tool.name);
        assert!(tool.output_schema.is_some(), "{}", tool.name);
        if tool.name != "status" {
            assert_eq!(tool.input_schema["additionalProperties"], json!(false), "{}", tool.name);
        }
    }
    for (name, def) in [("search", "SearchQuery"), ("history", "Side")] {
        let tool = tools.iter().find(|t| t.name == name).unwrap();
        assert_eq!(tool.input_schema["$defs"][def]["additionalProperties"], json!(false), "{name}");
    }
}

#[tokio::test]
async fn search_previews() {
    let fake = Fake::new(vec![
        ("q=lighthouse", Ok(SEARCH)),
        ("q=zz", Ok(r#"{"pagination": {"hasMore": false, "totalResults": 0}}"#)),
    ]);
    let (client, _) = connect(&fake).await;
    let args = json!({"queries": [
        {"text": " lighthouse ", "limit": 2},
        {"text": "zz", "status": "resolved", "sort": "end", "page": 3},
        {"text": "zz", "status": "any", "sort": "volume"},
    ]});
    let result = data(&call(&client, "search", args).await);
    let base = "https://gamma-api.polymarket.com/public-search";
    assert_eq!(
        fake.seen(),
        [
            format!("{base}?q=lighthouse&limit_per_type=2&page=1&events_status=active"),
            format!("{base}?q=zz&limit_per_type=10&page=3&events_status=resolved&sort=end_date&ascending=true"),
            format!("{base}?q=zz&limit_per_type=10&page=1&sort=volume"),
        ]
    );
    let first = &result["results"][0];
    assert_eq!((first["total"].as_u64(), first["has_more"].as_bool()), (Some(27), Some(true)));
    let event = &first["events"][0];
    assert_eq!(event["slug"], LIGHTHOUSE);
    assert_eq!(event["url"], "https://polymarket.com/event/harbor-lighthouse-opens-by");
    assert!(event.get("rules").is_none());
    let markets = event["markets"].as_array().unwrap();
    assert_eq!(markets.len(), 1, "settled markets are left out of an open event");
    assert_eq!(markets[0]["slug"], DECEMBER);
    assert_eq!(markets[0]["outcomes"][1]["name"], "No");
    assert_eq!(result["results"][1]["events"], json!([]));
}

#[tokio::test]
async fn search_keeps_going() {
    let fake = Fake::new(vec![("q=lighthouse", Ok(SEARCH)), ("q=x", Err(Error::Status(503, String::new())))]);
    let (client, _) = connect(&fake).await;
    let result = data(&call(&client, "search", json!({"queries": [{"text": "x"}, {"text": "lighthouse"}]})).await);
    assert_eq!(result["results"][0]["error"], "Polymarket returned HTTP 503");
    assert_eq!(result["results"][1]["events"].as_array().unwrap().len(), 2);

    let failed = call(&client, "search", json!({"queries": [{"text": "x"}]})).await;
    assert_eq!(failed.is_error, Some(true));
    assert_eq!(text(&failed), "every item failed:\nx: Polymarket returned HTTP 503");
}

#[tokio::test]
async fn search_rejects_before_sending() {
    let fake = idle();
    let (client, _) = connect(&fake).await;
    let args = json!({"queries": [{"text": " "}, {"text": "a", "page": 0, "limit": 20}, {"text": "b", "limit": 99}]});
    assert_eq!(
        text(&call(&client, "search", args).await),
        "nothing was sent; fix these arguments:\n\
         queries[0].text: is empty; use top to browse without words\n\
         queries[1].page: starts at 1\n\
         queries: limits add up to 50; at most 40 events per call"
    );
    let typo = call(&client, "search", json!({"queries": [{"text": "a", "tag": "x"}]})).await;
    assert!(text(&typo).contains("unknown field `tag`"), "{}", text(&typo));
    assert_eq!(text(&call(&client, "search", json!({"queries": []})).await), "queries: pass 1 to 5, got 0");
    assert!(fake.seen().is_empty());
}

#[tokio::test]
async fn top_builds_filters() {
    let fake = Fake::new(vec![("/events/keyset", Ok(EVENTS))]);
    let (client, _) = connect(&fake).await;
    let result = data(&call(&client, "top", json!({"tag": "Local News", "limit": 500})).await);
    let winner = &result["events"][0];
    assert_eq!(winner["markets"].as_array().unwrap().len(), 5);
    assert_eq!(winner["markets_matched"], 9, "the inactive placeholder is dropped");
    data(&call(&client, "top", json!({"sort": "end", "min_volume_shares": 5000})).await);
    let seen = fake.seen();
    assert_eq!(
        seen[0],
        "https://gamma-api.polymarket.com/events/keyset?closed=false&order=volume24hr&ascending=false&limit=20&tag_slug=local-news"
    );
    assert!(seen[1].contains("order=endDate&ascending=true&limit=10&end_date_min=20"), "{}", seen[1]);
    assert!(seen[1].ends_with("&volume_min=5000"), "{}", seen[1]);
}

#[tokio::test]
async fn events_reads_rules_and_moves() {
    let fake = Fake::new(vec![("/events/keyset", Ok(EVENTS)), ("/market-clarifications", Ok(NOTES))]);
    let (client, _) = connect(&fake).await;
    let url = format!("https://polymarket.com/event/{LIGHTHOUSE}/{DECEMBER}?tid=1");
    let args = json!({"events": [LIGHTHOUSE, "nope", url, format!("https://polymarket.com/event/{LIGHTHOUSE}/other")]});
    let result = data(&call(&client, "events", args).await);
    let seen = fake.seen();
    assert_eq!(
        seen[0],
        "https://gamma-api.polymarket.com/events/keyset?slug=harbor-lighthouse-opens-by&slug=nope&limit=50"
    );
    assert!(seen[1].contains("event_id=900001"), "{}", seen[1]);

    let results = result["results"].as_array().unwrap();
    let event = &results[0]["event"];
    assert!(event["rules"].as_str().unwrap().contains("lighthouse of Exampleton"));
    assert_eq!(event["clarifications"].as_array().unwrap().len(), 1);
    let markets = event["markets"].as_array().unwrap();
    assert_eq!(markets.len(), 3);
    let open = &markets[0];
    assert_eq!((open["slug"].as_str(), open["closed"].as_bool()), (Some(DECEMBER), Some(false)));
    for field in ["change_1h", "change_24h", "change_1w", "change_1m", "bid", "ask"] {
        assert!(open[field].is_f64(), "{field}");
    }
    assert_eq!(open["ends"], "2027-01-01T04:59:00Z");
    let settled = &markets[1];
    assert_eq!(settled["resolution"], "resolved");
    assert_eq!(settled["outcomes"][1]["price"], 1.0);
    assert!(settled["closed_at"].as_str().unwrap().ends_with('Z'));
    assert!(settled["rules"].is_string(), "its rules name another date");

    assert_eq!(results[1]["error"], "no event with slug \"nope\"; find it with search");
    assert_eq!(results[2]["event"]["markets"].as_array().unwrap().len(), 1);
    assert!(results[3]["error"].as_str().unwrap().contains("has no market \"other\""));
}

#[tokio::test]
async fn events_filters_and_flags() {
    let fake = Fake::new(vec![
        ("/events/keyset", Ok(EVENTS)),
        ("/market-clarifications", Err(Error::Status(500, "boom".into()))),
    ]);
    let (client, _) = connect(&fake).await;
    let slug = "exampleton-bake-off-winner-2028";
    let result = data(&call(&client, "events", json!({"events": [slug], "market_text": "PLUM"})).await);
    assert_eq!(result["clarifications_error"], "Polymarket returned HTTP 500: boom");
    assert_eq!(result["results"][0]["event"]["markets_matched"], 1);

    let all = data(&call(&client, "events", json!({"events": [slug], "limit": 9})).await);
    let markets = all["results"][0]["event"]["markets"].as_array().unwrap();
    let prices: Vec<f64> = markets.iter().map(|m| m["outcomes"][0]["price"].as_f64().unwrap()).collect();
    assert!(prices.is_sorted_by(|a, b| a >= b), "{prices:?}");
    assert!(markets.iter().all(|m| m.get("rules").is_none()), "too many markets to repeat rules");
}

#[tokio::test]
async fn history_follows_outcomes() {
    let fake = Fake::new(vec![("/markets", Ok(MARKETS)), ("/prices-history", Ok(HISTORY))]);
    let (client, recorder) = connect(&fake).await;
    let args = json!({"markets": [{"market": DECEMBER}, {"market": DECEMBER, "outcome": "no"}, {"market": DECEMBER, "outcome": "Maybe"}, {"market": "gone"}], "window": "1d", "points": 5});
    let mut request = params("history", args);
    request.set_progress_token(ProgressToken(NumberOrString::Number(7)));
    let result = data(&client.call_tool(request).await.unwrap());
    let base = "https://data-api.polymarket.com/v2/prices-history";
    assert_eq!(
        fake.seen(),
        [
            format!("https://gamma-api.polymarket.com/markets?slug={DECEMBER}&slug=gone&closed=any&limit=50"),
            format!("{base}?token_id={YES}&interval=1d"),
            format!("{base}?token_id={NO}&interval=1d"),
        ]
    );
    let results = result["results"].as_array().unwrap();
    assert_eq!(results[0]["outcome"], "Yes");
    let prices = &results[0]["prices"];
    assert_eq!(prices["points"].as_array().unwrap().len(), 5);
    assert_eq!(prices["points"][4], prices["last"]);
    assert!(prices["high"]["price"].as_f64() >= prices["first"]["price"].as_f64());
    assert_eq!(results[1]["outcome"], "No");
    assert_eq!(results[2]["error"], "no outcome \"Maybe\"; it has Yes, No");
    assert!(results[3]["error"].as_str().unwrap().starts_with("no market with slug \"gone\""));
    // Notifications may trail the response by a scheduler turn.
    tokio::task::yield_now().await;
    assert_eq!(recorder.progress.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn history_reads_periods() {
    let empty = r#"{"data": [], "pagination": {"next_cursor": null}}"#;
    let fake = Fake::new(vec![("/markets", Ok(MARKETS)), ("/prices-history", Ok(empty))]);
    let (client, _) = connect(&fake).await;
    let args = json!({"markets": [{"market": DECEMBER}], "start": "2026-01-01", "end": "2026-01-03T12:00:00Z"});
    let result = call(&client, "history", args).await;
    assert_eq!(text(&result), format!("every item failed:\n{DECEMBER}: no prices in this period; try window max"));
    assert!(fake.seen()[1].ends_with("&start=1767225600&end=1767441600"), "{}", fake.seen()[1]);
}

#[tokio::test]
async fn history_rejects_before_sending() {
    let fake = idle();
    let (client, _) = connect(&fake).await;
    let market = json!([{"market": DECEMBER}]);
    for (args, problem) in [
        (json!({"markets": market, "window": "1d", "start": "2026-01-01"}), "window: pass either"),
        (json!({"markets": market, "end": "2026-01-01"}), "end: needs start"),
        (json!({"markets": market, "start": "2026-01-01", "end": "2026-02-01"}), "start: at most 15 days"),
        (json!({"markets": market, "start": "2026-01-02", "end": "2026-01-01"}), "end: must be after start"),
        (json!({"markets": market, "start": "soon"}), "start: \"soon\" is not a time"),
        (json!({"markets": [{"market": "a b"}]}), "markets[0]: \"a b\" is not a market slug"),
        (json!({"markets": vec![json!({"market": "a"}); 4], "points": 200}), "points: 800 in all"),
        (json!({"markets": market, "window": "1y"}), "1y"),
    ] {
        let result = call(&client, "history", args).await;
        assert_eq!(result.is_error, Some(true));
        assert!(text(&result).contains(problem), "{problem}: {}", text(&result));
    }
    assert!(fake.seen().is_empty());
}

fn trade(wallet: &str, side: &str, slug: &str, usd: f64, timestamp: i64) -> Value {
    json!({
        "proxy_wallet": wallet, "side": side, "size": usd * 2.0, "price": 0.5, "timestamp": timestamp, "slug": slug,
        "title": "Open?", "event_slug": LIGHTHOUSE, "outcome": "Yes", "name": "x"
    })
}

fn trades(rows: Vec<Value>, cursor: Option<&str>) -> String {
    json!({"data": rows, "pagination": {"next_cursor": cursor}}).to_string()
}

fn stats(joined: i64) -> String {
    json!({"data": {"join_date": joined, "trades": 3, "all_time_pnl": {"position_pnl": -12.4}}}).to_string()
}

#[tokio::test]
async fn bets_finds_new_accounts() {
    let now = Utc::now().timestamp();
    let first = vec![
        trade("0xnew", "BUY", DECEMBER, 900.0, now - 60),
        trade("0xold", "BUY", DECEMBER, 5000.0, now - 120),
        trade("0xnew", "BUY", DECEMBER, 900.0, now - 3600),
    ];
    let second = vec![
        trade("0xsmall", "BUY", DECEMBER, 999.0, now - 7200),
        trade("0xbroken", "BUY", DECEMBER, 1500.0, now - 7200),
        trade("0xlate", "BUY", DECEMBER, 9000.0, now - 2 * DAY),
    ];
    let fake = Fake::new(vec![
        ("cursor=next", Ok(trades(second, Some("more")))),
        ("/trades", Ok(trades(first, Some("next")))),
        ("/events/keyset", Ok(EVENTS.to_string())),
        ("user=0xnew", Ok(stats(now - 3 * DAY))),
        ("user=0xold", Ok(stats(now - 400 * DAY))),
        ("user=0xbroken", Err(Error::Status(500, String::new()))),
    ]);
    let (client, _) = connect(&fake).await;
    let all = data(&call(&client, "bets", json!({"events": [LIGHTHOUSE, "nope"]})).await);
    let seen = fake.seen();
    let feed = "https://data-api.polymarket.com/v2/trades?event_id=900001%2C900003&taker_only=false&filter_type=CASH&filter_amount=50&limit=1000";
    assert_eq!(seen[1..3], [feed.to_string(), format!("{feed}&cursor=next")]);
    assert_eq!(seen.len(), 6, "stops at the window's edge and looks up three wallets");

    let wallets: Vec<&str> = all["bets"].as_array().unwrap().iter().map(|b| b["wallet"].as_str().unwrap()).collect();
    assert_eq!(wallets, ["0xold", "0xnew", "0xbroken"]);
    let new = &all["bets"][1];
    assert_eq!(
        (new["bought_usd"].as_f64(), new["shares"].as_f64(), new["fills"].as_u64()),
        (Some(1800.0), Some(3600.0), Some(2))
    );
    assert_eq!((new["account"]["age_days"].as_i64(), new["account"]["profit_usd"].as_f64()), (Some(2), Some(-12.0)));
    assert_eq!(all["bets"][2]["account"], Value::Null);
    assert_eq!((all["complete"].as_bool(), all["age_unknown"].as_u64()), (Some(true), Some(1)));
    assert_eq!(all["not_found"], json!(["nope"]));

    let fresh = data(&call(&client, "bets", json!({"events": [LIGHTHOUSE], "max_account_age_days": 7})).await);
    assert_eq!(fresh["bets"].as_array().unwrap().len(), 1);
    assert_eq!(fresh["bets"][0]["wallet"], "0xnew");
    assert_eq!((fresh["matched"].as_u64(), fresh["accounts_checked"].as_u64()), (Some(3), Some(3)));
}

#[tokio::test]
async fn bets_covers_the_window() {
    let since = Utc::now().timestamp() - DAY;
    let fake = Fake::new(vec![
        ("cursor=next", Ok(trades(vec![trade("0xa", "BUY", DECEMBER, 500.0, since + 60)], None))),
        ("/trades", Ok(trades(vec![trade("0xa", "BUY", DECEMBER, 500.0, since + 7200)], Some("next")))),
        ("/events/keyset", Ok(EVENTS.to_string())),
        ("/user-stats", Ok(stats(since - DAY))),
    ]);
    let (client, _) = connect(&fake).await;
    let result = data(&call(&client, "bets", json!({"events": [LIGHTHOUSE]})).await);
    assert_eq!(result["complete"], true);
    let covered = DateTime::parse_from_rfc3339(result["covered_from"].as_str().unwrap()).unwrap().timestamp();
    assert!((since..since + 30).contains(&covered), "{}", result["covered_from"]);
}

#[tokio::test]
async fn bets_admits_partial_window() {
    let now = Utc::now().timestamp();
    let page = trades(vec![trade("0xa", "BUY", "another-market", 5000.0, now - 60)], Some("next"));
    let fake = Fake::new(vec![("/trades", Ok(page)), ("/events/keyset", Ok(EVENTS.to_string()))]);
    let (client, _) = connect(&fake).await;
    let url = format!("https://polymarket.com/event/{LIGHTHOUSE}/{DECEMBER}");
    let result = data(&call(&client, "bets", json!({"events": [url]})).await);
    assert_eq!(fake.seen().len(), 6, "five trade pages at most");
    assert_eq!(result["complete"], false);
    assert_eq!(result["bets"], json!([]), "a market URL keeps only that market");
}

#[tokio::test]
async fn bets_rejects() {
    let fake = Fake::new(vec![("/events/keyset", Ok(r#"{"events": []}"#))]);
    let (client, _) = connect(&fake).await;
    let low = call(&client, "bets", json!({"events": [LIGHTHOUSE], "min_usd": 5})).await;
    assert_eq!(text(&low), "nothing was sent; fix these arguments:\nmin_usd: must be at least 100");
    assert!(fake.seen().is_empty());
    let none = call(&client, "bets", json!({"events": ["nope"]})).await;
    assert_eq!(text(&none), "no such event: nope; find slugs with search");
    assert_eq!(fake.seen().len(), 1);
}

#[tokio::test]
async fn holders_by_outcome() {
    let fake = Fake::new(vec![("/markets", Ok(MARKETS)), ("/holders", Ok(HOLDERS)), ("/user-stats", Ok(STATS))]);
    let (client, _) = connect(&fake).await;
    let result = data(&call(&client, "holders", json!({"markets": [DECEMBER, "gone"], "limit": 2})).await);
    assert_eq!(
        fake.seen()[1],
        "https://data-api.polymarket.com/v2/holders?condition=0x903999323b4c27854dd5eb2c4f13a85f3fe16df4540cdc972cb2758699a40e21&limit=2&include_pnl=true"
    );
    let outcomes = result["results"][0]["outcomes"].as_array().unwrap();
    assert_eq!((outcomes[0]["outcome"].as_str(), outcomes[1]["outcome"].as_str()), (Some("Yes"), Some("No")));
    let top = &outcomes[0]["holders"][0];
    assert_eq!((top["shares"].as_f64(), top["cost_usd"].as_f64()), (Some(12000.0), Some(3000.0)));
    assert_eq!(top["account"]["joined"], "2026-06-01T08:00:00Z");
    assert!(result["results"][1]["error"].as_str().unwrap().contains("event slugs do not work here"));
}

#[tokio::test]
async fn holders_survives_failed_lookups() {
    let fake = Fake::new(vec![
        ("/markets", Ok(MARKETS)),
        ("/holders", Ok(HOLDERS)),
        ("/user-stats", Err(Error::Transport("timed out".into()))),
    ]);
    let (client, _) = connect(&fake).await;
    let result = data(&call(&client, "holders", json!({"markets": [DECEMBER]})).await);
    assert_eq!(result["accounts_failed"], 4);
    assert_eq!(result["results"][0]["outcomes"][0]["holders"][0]["account"], Value::Null);
}

#[tokio::test]
async fn status_reports() {
    let fake = Fake::new(vec![("gamma-api.polymarket.com/status", Ok("OK")), ("/v2/status", Ok(STATUS))]);
    let (client, _) = connect(&fake).await;
    let result = data(&call(&client, "status", json!({})).await);
    assert_eq!((result["ok"].as_bool(), result["gamma"].as_str()), (Some(true), Some("answers")));
    assert!(result["data"].as_str().unwrap().ends_with("s behind"));

    let down = Fake::new(vec![("gamma-api", Ok("OK")), ("/v2/status", Err(Error::Status(410, "retired".into())))]);
    let (client, _) = connect(&down).await;
    let result = data(&call(&client, "status", json!({})).await);
    assert_eq!(
        (result["ok"].as_bool(), result["data"].as_str()),
        (Some(false), Some("Polymarket returned HTTP 410: retired"))
    );
}
