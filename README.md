# polymarket-mcp

MCP server for reading [Polymarket](https://polymarket.com), a betting market on real events.

It finds events, reads their odds and the rules that settle them, follows prices over time, and shows the big bets and who holds what, so an agent can say what the market thinks and how sure it is. It is read-only: no account, no wallet, no trading.

This is an unofficial tool. It is not made or supported by Polymarket.

## Install

You need Rust 1.88 or newer.

```sh
cargo install --git https://github.com/Servus-Altissimi/polymarket-mcp
claude mcp add --scope user polymarket -- ~/.cargo/bin/polymarket-mcp
```

To have an agent set it up, point it at [`SETUP.md`](SETUP.md).

## Tools

| Tool | |
|---|---|
| `search` | Up to 5 topic searches at once, over open or settled events |
| `top` | The busiest events, or the ones that end soonest, overall or in one tag |
| `events` | Up to 10 events in full: rules, clarifications, and the odds, moves and volume of every market |
| `history` | Prices of up to 10 markets over time: first, last, high, low and evenly spaced points |
| `bets` | Big recent bets, with the age, experience and profit of each account |
| `holders` | The biggest holders of each outcome, with what they paid |
| `status` | Whether both APIs answer, and how fresh the trades are |

Prices run from 0 to 1 and are the implied chance, so 0.12 is 12%. Volumes are in shares. Only fields that end in `_usd` are dollars.

`bets` adds up the fills of one wallet on one outcome, so an order in small pieces still shows. A new account with a big bet is only a hint: people open several wallets, and a bet can be a hedge.

If one event or market fails, the others still come back. Wrong arguments fail the whole call before anything is sent.

## How it reads the site

- It uses the public APIs behind the site, `gamma-api.polymarket.com` and `data-api.polymarket.com`. A change on their side can break it.
- It fetches only what a call asks for, with no retries. Requests are not spaced out. `bets` is the heaviest: up to 5 pages of trades and 100 account lookups, 8 at a time.
- Its `User-Agent` says `polymarket-mcp` and the version.
- It does not read `robots.txt`. When this was written, `polymarket.com` allowed everything there and the two APIs had none.
- `bets` and `holders` return wallet addresses and the names people chose for them. Both are public on Polymarket.

## Development

```sh
cargo test                              # offline, against a fake API
cargo test --test live -- --ignored     # against the real APIs
```
