use std::{future::Future, time::Duration};

use serde::Deserialize;

use crate::{Error, text};

const TIMEOUT: Duration = Duration::from_secs(15);
const REASON_CHARS: usize = 200;

/// The one network call the server makes. Tests swap in a fake that serves fixtures.
pub trait Fetch: Send + Sync + 'static {
    /// GETs `url` and returns the body of a 2xx response.
    fn get(&self, url: &str) -> impl Future<Output = Result<String, Error>> + Send;
}

/// [`Fetch`] over HTTPS, with a timeout and no retries.
pub struct Http {
    client: reqwest::Client,
}

#[derive(Deserialize)]
struct Refusal {
    error: String,
}

impl Http {
    pub fn new() -> Result<Self, Error> {
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .user_agent(concat!("polymarket-mcp/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(transport)?;
        Ok(Self { client })
    }
}

impl Fetch for Http {
    async fn get(&self, url: &str) -> Result<String, Error> {
        let response = self.client.get(url).send().await.map_err(transport)?;
        let status = response.status();
        let body = response.text().await.map_err(transport)?;
        if status.is_success() {
            return Ok(body);
        }
        let reason = serde_json::from_str::<Refusal>(&body).map(|r| text::clip(&r.error, REASON_CHARS));
        Err(Error::Status(status.as_u16(), reason.unwrap_or_default()))
    }
}

fn transport(e: reqwest::Error) -> Error {
    Error::Transport(if e.is_timeout() { "timed out".into() } else { e.without_url().to_string() })
}
