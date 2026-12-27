use chrono::{DateTime, SecondsFormat, Utc};
use reqwest::Url;

const MAX_SLUG: usize = 200;

/// The first `max` characters of `text`, trimmed, with "..." when cut.
pub fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        Some((cut, _)) => format!("{}...", text[..cut].trim_end()),
        None => text.to_string(),
    }
}

/// Epoch seconds as RFC 3339 UTC.
pub fn time(seconds: i64) -> String {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Gamma writes "2026-02-03 07:51:36+00" next to RFC 3339; both become RFC 3339 UTC.
pub fn date(raw: &str) -> String {
    DateTime::parse_from_rfc3339(raw)
        .or_else(|_| DateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f%#z"))
        .map_or_else(|_| raw.to_string(), |t| t.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// Epoch seconds from RFC 3339 or a plain UTC date.
pub fn instant(raw: &str) -> Result<i64, String> {
    let raw = raw.trim();
    DateTime::parse_from_rfc3339(raw)
        .or_else(|_| DateTime::parse_from_rfc3339(&format!("{raw}T00:00:00Z")))
        .map(|t| t.timestamp())
        .map_err(|_| format!("{raw:?} is not a time like 2026-12-27 or 2026-12-27T10:00:00Z"))
}

/// An event slug, and the market slug when a URL names one.
pub fn event(raw: &str) -> Result<(String, Option<String>), String> {
    let wrong = || format!("{raw:?} is not an event slug or a polymarket.com/event/ URL");
    if let Some(slug) = slug(raw) {
        return Ok((slug, None));
    }
    let path = path(raw).ok_or_else(wrong)?;
    match path.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["event", event] => Ok((event.to_string(), None)),
        ["event", event, market] => Ok((event.to_string(), Some(market.to_string()))),
        _ => Err(wrong()),
    }
}

/// A market slug, from the slug itself or a URL that names one market.
pub fn market(raw: &str) -> Result<String, String> {
    if let Some(slug) = slug(raw) {
        return Ok(slug);
    }
    let path = path(raw).unwrap_or_default();
    match path.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["market", market] | ["event", _, market] => Ok(market.to_string()),
        ["event", event] => Err(format!("that URL is an event; get its market slugs from events with {event:?}")),
        _ => Err(format!("{raw:?} is not a market slug or a polymarket.com market URL")),
    }
}

fn slug(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let valid = (1..=MAX_SLUG).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    valid.then(|| raw.to_string())
}

/// Path segments of a polymarket.com URL, each a valid slug, without a leading language code.
fn path(raw: &str) -> Option<Vec<String>> {
    let url = Url::parse(raw.trim()).ok()?;
    if url.scheme() != "https" || !matches!(url.host_str(), Some("polymarket.com" | "www.polymarket.com")) {
        return None;
    }
    let mut segments = url.path_segments()?.filter(|s| !s.is_empty()).map(slug).collect::<Option<Vec<_>>>()?;
    if segments.first().is_some_and(|s| s.len() == 2) {
        segments.remove(0);
    }
    Some(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_on_characters() {
        assert_eq!(clip("  Zoë ", 3), "Zoë");
        assert_eq!(clip("Zoë-Anna", 3), "Zoë...");
        assert_eq!(clip("", 5), "");
    }

    #[test]
    fn reads_both_date_forms() {
        assert_eq!(date("2026-02-03 07:51:36+00"), "2026-02-03T07:51:36Z");
        assert_eq!(date("2027-01-01T04:59:00Z"), "2027-01-01T04:59:00Z");
        assert_eq!(date("soon"), "soon");
    }

    #[test]
    fn reads_instants() {
        assert_eq!(instant("1970-01-02"), Ok(86400));
        assert_eq!(instant("1970-01-01T01:00:00+01:00"), Ok(0));
        assert!(instant("yesterday").is_err());
    }

    #[test]
    fn reads_event_refs() {
        let event_only = Ok(("a-b".to_string(), None));
        assert_eq!(event(" a-b "), event_only);
        assert_eq!(event("https://polymarket.com/event/a-b?tid=1#x"), event_only);
        assert_eq!(event("https://polymarket.com/nl/event/a-b/"), event_only);
        assert_eq!(event("https://polymarket.com/event/a-b/c"), Ok(("a-b".into(), Some("c".into()))));
        for bad in ["", "a b", "../x", "https://evil.example/event/a", "http://polymarket.com/event/a", "a?x=1"] {
            assert!(event(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reads_market_refs() {
        assert_eq!(market("c"), Ok("c".into()));
        assert_eq!(market("https://polymarket.com/event/a/c"), Ok("c".into()));
        assert_eq!(market("https://polymarket.com/market/c"), Ok("c".into()));
        assert!(market("https://polymarket.com/event/a").unwrap_err().contains("events with \"a\""));
        assert!(market("https://polymarket.com/").is_err());
    }
}
