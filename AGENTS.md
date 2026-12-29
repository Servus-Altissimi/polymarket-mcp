# Notes for agents

To install the server for someone, follow `SETUP.md`. This file is for changing it.

- `src/server.rs` has the tools. `src/api.rs` has the addresses and answer shapes,
  `src/event.rs`, `src/history.rs` and `src/bets.rs` each build one kind of output.
- `Fetch` in `src/fetch.rs` is the only network call. Tests swap in a fake.
- Polymarket ignores parameters it does not know and still answers 200. Prove a new filter
  in `tests/live.rs` before relying on it.
- Volumes are shares. Only a field that ends in `_usd` may hold dollars.
- When a list was cut or a lookup failed, say so in the output.
- Every tool needs a test: `registration` in `tests/tools.rs` checks the list.
- Fixtures copy the shape of the real answers with made-up events, wallets and names. Keep
  real ones out.

Before you are done:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
