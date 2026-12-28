//! Polymarket's public read APIs as an MCP server.

mod api;
mod bets;
mod error;
mod event;
mod fetch;
mod history;
mod server;
mod text;

pub use error::Error;
pub use fetch::{Fetch, Http};
pub use server::Server;
