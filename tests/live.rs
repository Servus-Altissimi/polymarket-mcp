//! Against the real API. Opt-in: `cargo test --test live -- --ignored`.

use polymarket::{Http, Server};
use rmcp::{RoleClient, ServiceExt, model::CallToolRequestParams, service::RunningService};
use serde_json::{Value, json};

async fn connect() -> RunningService<RoleClient, ()> {
    let (server_io, client_io) = tokio::io::duplex(1 << 16);
    let server = Server::new(Http::new().unwrap());
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    ().serve(client_io).await.unwrap()
}

async fn call(client: &RunningService<RoleClient, ()>, name: &'static str, args: Value) -> Value {
    let params = CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    let result = client.call_tool(params).await.unwrap();
    assert_ne!(result.is_error, Some(true), "{:?}", result.content);
    result.structured_content.unwrap()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a Vec<Value> {
    value[key].as_array().unwrap()
}

#[tokio::test]
#[ignore = "hits polymarket.com"]
async fn search_filters() {
    let client = connect().await;
    let args = json!({"queries": [
        {"text": "trump", "limit": 5},
        {"text": "trump", "status": "resolved", "limit": 5},
        {"text": "trump", "sort": "volume", "limit": 5},
        {"text": "trump", "limit": 5, "page": 2},
    ]});
    let found = call(&client, "search", args).await;
    let results = list(&found, "results");
    assert!(list(&results[0], "events").iter().all(|e| e["closed"] == false));
    assert!(list(&results[1], "events").iter().all(|e| e["closed"] == true));
    let volumes: Vec<f64> = list(&results[2], "events").iter().map(|e| e["volume_shares"].as_f64().unwrap()).collect();
    assert!(volumes.is_sorted_by(|a, b| a >= b), "{volumes:?}");
    assert_ne!(results[0]["events"][0]["slug"], results[3]["events"][0]["slug"]);
}

#[tokio::test]
#[ignore = "hits polymarket.com"]
async fn follows_a_top_event() {
    let client = connect().await;
    let top = call(&client, "top", json!({"tag": "politics", "limit": 3})).await;
    let events = list(&top, "events");
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|e| list(e, "tags").contains(&json!("politics"))));
    let none = call(&client, "top", json!({"tag": "no-such-tag-here"})).await;
    assert!(list(&none, "events").is_empty());
    let ending = call(&client, "top", json!({"sort": "end", "min_volume_shares": 100000, "limit": 5})).await;
    assert!(list(&ending, "events").iter().all(|e| e["volume_shares"].as_f64() >= Some(100000.0)));

    let slugs: Vec<&Value> = events.iter().map(|e| &e["slug"]).collect();
    let detail = call(&client, "events", json!({"events": slugs, "limit": 2})).await;
    let detail = list(&detail, "results");
    assert!(detail.iter().all(|r| r["event"]["rules"].is_string()));

    let market = &detail[0]["event"]["markets"][0]["slug"];
    let sides = json!([{"market": market}, {"market": market, "outcome": "No"}]);
    for window in ["1h", "6h", "1d", "1w", "1m", "max"] {
        let history = call(&client, "history", json!({"markets": sides, "window": window, "points": 10})).await;
        let results = list(&history, "results");
        let last = |i: usize| results[i]["prices"]["last"]["price"].as_f64().unwrap();
        assert!((last(0) + last(1) - 1.0).abs() < 0.05, "{window}: {results:?}");
    }

    let holders = call(&client, "holders", json!({"markets": [market], "limit": 3})).await;
    assert_eq!(list(&holders["results"][0], "outcomes").len(), 2);
}

#[tokio::test]
#[ignore = "hits polymarket.com"]
async fn bets_filters() {
    let client = connect().await;
    let top = call(&client, "top", json!({"tag": "politics", "limit": 2})).await;
    let slugs: Vec<&Value> = list(&top, "events").iter().map(|e| &e["slug"]).collect();
    let all = call(&client, "bets", json!({"events": slugs, "hours": 72, "min_usd": 500})).await;
    let bets = list(&all, "bets");
    assert!(!bets.is_empty(), "{all}");
    assert!(bets.iter().all(|b| b["bought_usd"].as_f64() >= Some(500.0)));
    assert!(bets.iter().any(|b| b["account"]["age_days"].is_i64()));
    let args = json!({"events": slugs, "hours": 72, "min_usd": 500, "max_account_age_days": 60});
    let fresh = call(&client, "bets", args).await;
    assert!(list(&fresh, "bets").iter().all(|b| b["account"]["age_days"].as_i64().unwrap() <= 60));
}

#[tokio::test]
#[ignore = "hits polymarket.com"]
async fn status_answers() {
    let status = call(&connect().await, "status", json!({})).await;
    assert_eq!(status["ok"], true, "{status}");
}
