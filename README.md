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
- **ml-enhanced predictions**: smartcore-based models for microstructure, toxicity detection, and execution timing
- **risk management**: position limits, loss limits, kill switches
- **paper trading**: test strategies without risking capital

## architecture

```
websocket feeds → orderbook → strategy → risk manager → execution
                      ↓
                 ml predictor (microstructure, toxicity, timing)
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

# run with ML predictions enabled
RUST_LOG=info cargo run --features ml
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
│   │   └── ml_enhanced/  # ml-enhanced strategy
│   ├── ml/               # machine learning (requires --features ml)
│   │   ├── features.rs   # feature extraction from orderbooks
│   │   ├── models.rs     # model types and configs
│   │   └── predictor.rs  # inference and training
│   ├── risk/             # risk management
│   ├── execution/        # order execution
│   └── utils/            # decimal handling, errors
├── config/
│   └── default.toml      # default config
├── models/               # trained ml models (auto-generated)
│   ├── microstructure.json
│   ├── toxicity.json
│   └── timing.json
└── benches/              # performance benchmarks
```

## commands

```bash
cargo run                    # run system (heuristic fallbacks)
cargo run --features ml      # run with ml predictions
cargo test                   # run tests
cargo test --features ml     # run tests including ml
cargo bench                  # run benchmarks
cargo clippy                 # lint
cargo fmt                    # format
```

## ml models

when running with `--features ml`, the system uses smartcore random forest models:

| model | purpose | output |
|-------|---------|--------|
| microstructure | predict if follower exchange follows leader | probability (0-1) |
| toxicity | detect informed/toxic order flow | toxicity score (0-1) |
| timing | optimal execution timing | execute now probability |

### first run

on first run, bootstrap models are trained (~30s) and saved to `models/`. subsequent runs load instantly.

### collecting training data

for production models, collect historical orderbook data:

```bash
# 1. run in paper mode with logging enabled
RUST_LOG=debug cargo run --features ml > orderbook_data.log 2>&1

# 2. extract features from logs (example)
grep "MarketFeatures" orderbook_data.log > features.csv
```

**data requirements:**
- minimum 10,000 orderbook snapshots per model
- capture both exchanges simultaneously
- include varied market conditions (trending, ranging, volatile)
- label data with actual outcomes (did follower follow? was order toxic?)

### expected performance

| metric | bootstrap | with historical data |
|--------|-----------|---------------------|
| microstructure accuracy | ~60% | 70-80% |
| toxicity detection | ~55% | 65-75% |
| timing improvement | baseline | +10-20% fill rate |
| inference latency | <1ms | <1ms |

**note**: bootstrap models provide a starting point. real edge comes from training on your collected historical data.

### retraining

delete `models/*.json` and restart to retrain, or use the `ModelTrainer` API:

```rust
use hft::ml::predictor::ModelTrainer;
use hft::ml::models::ModelType;

let trainer = ModelTrainer::new(ModelType::Microstructure)
    .max_depth(8)
    .n_trees(150);

// train on your collected data
let model = trainer.train(&features, &labels, n_samples)?;
ModelTrainer::save(&model, Path::new("models/microstructure.json"))?;
```

**fallback**: without `--features ml`, the system uses fast heuristic fallbacks with no training required.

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
