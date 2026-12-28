use polymarket::{Http, Server};
use rmcp::{ServiceExt, transport::stdio};
use tracing_subscriber::filter::LevelFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // stdout carries the protocol; diagnostics go to stderr only.
    tracing_subscriber::fmt().with_writer(std::io::stderr).with_ansi(false).with_max_level(LevelFilter::WARN).init();
    Server::new(Http::new()?).serve(stdio()).await?.waiting().await?;
    Ok(())
}
