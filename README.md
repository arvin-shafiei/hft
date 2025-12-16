# hft - crypto arbitrage system

low-latency cryptocurrency arbitrage trading system in rust.

## ⚠️ disclaimer

**for educational purposes only.**

- provided "as-is" without warranties
- may contain bugs that could result in financial losses
- you are solely responsible for any financial decisions

---

## features

- **low-latency**: sub-millisecond orderbook updates and signal detection
- **cross-exchange arbitrage**: detect price differences across binance & coinbase
- **risk management**: position limits, loss limits, kill switches
- **paper trading**: test strategies without risking capital

## architecture

```
websocket feeds → orderbook → strategy → risk manager → execution
```

## quick start

```bash
# clone
git clone https://github.com/arvin-shafiei/hft.git
cd hft

# setup env
cp .env.example .env
# edit .env with your API keys

# run (paper mode by default)
RUST_LOG=info cargo run
```

## configuration

**`.env`** - api keys and trading mode (paper/testnet/live)

**`config/default.toml`** - trading pairs, risk parameters

## project structure

```
hft/
├── src/
│   ├── main.rs           # entry point
│   ├── lib.rs            # library root
│   ├── config/           # config loading
│   ├── exchange/         # exchange integrations
│   │   ├── binance/      # binance websocket + rest
│   │   └── coinbase/     # coinbase websocket + rest
│   ├── orderbook/        # orderbook management
│   ├── strategy/         # arbitrage detection
│   ├── risk/             # risk management
│   ├── execution/        # order execution
│   └── utils/            # decimal handling, errors
├── config/
│   └── default.toml      # default config
└── benches/              # performance benchmarks
```

## commands

```bash
cargo run                    # run system
cargo test                   # run tests
cargo bench                  # run benchmarks
cargo clippy                 # lint
cargo fmt                    # format
```

## trading modes

| mode | description | risk |
|------|-------------|------|
| `paper` | simulated trades, no real orders | none |
| `testnet` | real orders on exchange testnets | none |
| `live` | real orders with real money | **high** |

**always start with paper mode.**

## risk management

- **position limits**: max exposure per asset
- **daily loss limit**: stop trading after max loss
- **kill switch**: emergency shutdown
- **stale data detection**: reject signals on old data
- **rate limiting**: prevent api ban

## supported exchanges

| exchange | websocket | rest | status |
|----------|-----------|------|--------|
| binance | ✅ | ✅ | working |
| coinbase | ✅ | ✅ | working |

## license

MIT
