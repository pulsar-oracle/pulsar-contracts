# Pulsar

> Decentralized oracle network for Soroban smart contracts on Stellar.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)
[![Built for Stellar](https://img.shields.io/badge/Built%20for-Stellar-black)](https://stellar.org)

Pulsar is an open-source, decentralized oracle protocol purpose-built for the Soroban smart contract platform on Stellar. It enables Soroban contracts to securely consume real-world data — price feeds, event outcomes, weather data, sports results, and any off-chain information — in a trustless and permissionless way.

Without an oracle network, smart contracts on Soroban are isolated from the outside world. DeFi protocols can't price assets, insurance contracts can't respond to events, and prediction markets can't settle outcomes. Pulsar solves this.

---

## Table of Contents

- [How It Works](#how-it-works)
- [Features](#features)
- [Architecture](#architecture)
- [Project Structure](#project-structure)
- [Testnet Deployment](#testnet-deployment)
- [Getting Started](#getting-started)
- [Usage](#usage)
- [Running a Feeder Node](#running-a-feeder-node)
- [Supported Data Feeds](#supported-data-feeds)
- [Roadmap](#roadmap)
- [Contributing](#contributing)
- [License](#license)

---

## How It Works

Pulsar operates in two layers:

1. **Off-chain feeder nodes** — Independent operators run feeder nodes that fetch data from external sources (CEXs, APIs, etc.), sign it with their private key, and submit it to the Pulsar aggregator contract on Stellar.

2. **On-chain aggregator contract** — A Soroban smart contract receives submissions from multiple feeders, applies an aggregation function (median by default), and stores the result. Any Soroban contract can then read from Pulsar with a single cross-contract call.

This design ensures no single entity controls the data, and any manipulation requires compromising a majority of registered feeder nodes.

---

## Features

- **Decentralized** — Multiple independent feeder nodes aggregate data; no single point of failure or control
- **Soroban-native** — Contracts are written in Rust using the Soroban SDK; zero external dependencies at the contract level
- **Permissionless reads** — Any Soroban contract can consume Pulsar data feeds without whitelisting
- **Extensible feed adapters** — Add new data sources by implementing the `FeedAdapter` interface in the feeder node
- **Slashing-ready architecture** — Feeder stake and slashing logic designed in from day one (implementation in roadmap)
- **Testnet & Mainnet support** — Works on Stellar Testnet and Mainnet

---

## Architecture

```
┌─────────────────────────────────────────────────────┐
│                   Off-Chain Layer                   │
│                                                     │
│  ┌──────────┐  ┌──────────┐  ┌──────────┐          │
│  │ Feeder 1 │  │ Feeder 2 │  │ Feeder N │          │
│  │  Node    │  │  Node    │  │  Node    │          │
│  └────┬─────┘  └────┬─────┘  └────┬─────┘          │
│       │             │             │                 │
└───────┼─────────────┼─────────────┼─────────────────┘
        │             │             │
        ▼             ▼             ▼
┌─────────────────────────────────────────────────────┐
│                  Stellar Network                    │
│                                                     │
│  ┌──────────────────────────────────────────────┐   │
│  │         Pulsar Aggregator Contract           │   │
│  │  - Collects submissions from feeders         │   │
│  │  - Computes median                           │   │
│  │  - Stores latest value + timestamp           │   │
│  └──────────────────────┬───────────────────────┘   │
│                         │                           │
│              ┌──────────▼──────────┐                │
│              │  Consumer Contracts │                │
│              │  (DeFi, Insurance,  │                │
│              │   Prediction, etc.) │                │
│              └─────────────────────┘                │
└─────────────────────────────────────────────────────┘
```

---

## Project Structure

This repository contains the on-chain Soroban contracts. The rest of Pulsar lives in sibling repositories:

| Repository | Contents |
|------------|----------|
| **pulsar-contracts** (this repo) | Soroban aggregator contract (Rust) |
| [pulsar-feeder](https://github.com/pulsar-oracle/pulsar-feeder) | Off-chain feeder node (TypeScript) |
| [pulsar-frontend](https://github.com/pulsar-oracle/pulsar-frontend) | Landing page |

```
pulsar-contracts/
├── Cargo.toml              # Cargo workspace
├── contracts/              # Aggregator contract crate
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs          # Contract entry points
│       ├── admin.rs
│       ├── aggregator.rs
│       ├── config.rs
│       ├── errors.rs
│       ├── feeders.rs
│       ├── feeds.rs
│       ├── ttl.rs
│       └── types.rs
├── CONTRIBUTING.md
├── LICENSE
└── README.md
```

---

## Testnet Deployment

| | |
|---|---|
| Contract ID | [`CAPWRBNZUJQDKAGWF4HSKO65BTEUYSHFPUCPYDIE6PZ2FMHQDL3ZR4LI`](https://stellar.expert/explorer/testnet/contract/CAPWRBNZUJQDKAGWF4HSKO65BTEUYSHFPUCPYDIE6PZ2FMHQDL3ZR4LI) |
| Admin | `GCTORR4RUTZWZSWOAW3BEMSMTXK7NACCNMDUKKPPZ3GC33Z7A25QZ63P` |
| Feeds | `XLM_USD`, `BTC_USD`, `ETH_USD` |
| Config | 3 feeders per round, 300 s freshness window |
| Wasm SHA-256 | `cf2c4f6c209ea739c04f9b714e10573cbbc3001470d3de65b65bfaebd4f5ef50` |

Built from commit `63f8bcd` with rustc 1.100.1. To check the deployed code is this source, build that commit with the same toolchain (`cargo build --target wasm32v1-none --release`; other compiler versions produce a different hash), run `shasum -a 256` on the wasm, and compare it with the hash Stellar Expert shows for the contract.

No feeders are approved yet, so the feeds have no value until three feeders are submitting. To read a feed (any funded testnet account works as the source; `--send no` only simulates, so it's free):

```bash
stellar contract invoke --id CAPWRBNZUJQDKAGWF4HSKO65BTEUYSHFPUCPYDIE6PZ2FMHQDL3ZR4LI --network testnet \
  --source-account YOUR_ACCOUNT --send no \
  -- get_no_older_than --feed_id XLM_USD --max_age 300
```

To run a feeder against this deployment, see [pulsar-feeder](https://github.com/pulsar-oracle/pulsar-feeder) and ask the admin to approve your address.

---

## Getting Started

### Prerequisites

- [Rust](https://rustup.rs/) 1.84 or newer with the `wasm32v1-none` target
- [Stellar CLI](https://developers.stellar.org/docs/tools/developer-tools/cli/stellar-cli)
- A Stellar account with XLM (for contract deployment)

```bash
# Add Wasm target
rustup target add wasm32v1-none
```

> Don't build with `wasm32-unknown-unknown`: since Rust 1.82 it enables WebAssembly features (reference-types) that the Soroban VM rejects, so the contract fails to upload.

### Install

```bash
git clone https://github.com/pulsar-oracle/pulsar-contracts.git
cd pulsar-contracts

cargo build --target wasm32v1-none --release
cargo test   # includes a test that loads the built wasm into the Soroban VM
```

### Deploy the Aggregator Contract (Testnet)

The admin is passed to the contract's constructor, so it's set in the same transaction that creates the contract and nobody can claim it in between:

```bash
stellar contract deploy \
  --wasm target/wasm32v1-none/release/pulsar_contracts.wasm \
  --network testnet \
  --source YOUR_SECRET_KEY \
  -- --admin ADMIN_ADDRESS
```

### Configure Feeds and Feeders

Only feeders approved by the admin can submit data. After deploying, register the feeds you want to serve and add each feeder node's address:

```bash
CONTRACT_ID=C...   # printed by `stellar contract deploy`

stellar contract invoke --id $CONTRACT_ID --network testnet --source ADMIN_SECRET_KEY \
  -- register_feed --feed_id XLM_USD

stellar contract invoke --id $CONTRACT_ID --network testnet --source ADMIN_SECRET_KEY \
  -- add_feeder --feeder FEEDER_ADDRESS
```

`is_feeder --feeder ADDRESS` returns whether an address is currently approved. `remove_feeder` revokes a feeder; any submission it left in an open round is discarded. `remove_feed --feed_id XLM_USD` retires a feed and deletes its last value, so consumers get `None` rather than a price nobody updates. `set_admin --new_admin ADDRESS` hands over admin rights and must be signed by both the current and the new admin.

By default a feed aggregates once 3 distinct authorized feeders have submitted within 300 seconds. The admin can change both:

```bash
stellar contract invoke --id $CONTRACT_ID --network testnet --source ADMIN_SECRET_KEY \
  -- set_config --min_submissions 5 --max_age 120
```

`max_age` must be between 1 and 86,400 seconds. Read the current values with `config`.

### Upgrade the Contract

The admin can replace the contract's code in place. The address and all stored data (admin, feeders, feeds, latest values) are kept, so consumer contracts don't need to change anything:

```bash
cargo build --target wasm32v1-none --release
WASM_HASH=$(stellar contract upload --network testnet --source ADMIN_SECRET_KEY \
  --wasm target/wasm32v1-none/release/pulsar_contracts.wasm)

stellar contract invoke --id $CONTRACT_ID --network testnet --source ADMIN_SECRET_KEY \
  -- upgrade --new_wasm_hash $WASM_HASH

stellar contract invoke --id $CONTRACT_ID --network testnet -- version
```

Upgradability means consumers trust the admin key not to swap in malicious code; protect it accordingly (for example with a multisig account).

---

## Usage

### Reading a Feed in Your Soroban Contract

```rust
use soroban_sdk::{contract, contractimpl, symbol_short, Address, Env};

#[contractimpl]
impl YourContract {
    pub fn get_xlm_price(env: Env, pulsar_contract: Address) -> i128 {
        let feed_id = symbol_short!("XLM_USD");
        let client = pulsar_contracts::Client::new(&env, &pulsar_contract);
        // Refuse prices older than 5 minutes rather than acting on stale data.
        let feed = client
            .get_no_older_than(&feed_id, &300)
            .expect("price missing or stale");
        feed.value // scaled by 1_000_000 (e.g. 1_050_000 = $1.05)
    }
}
```

### Errors

`submit` and `set_config` fail with a typed error that clients see as `Error(Contract, #N)`:

| Code | Error | Meaning |
|------|-------|---------|
| 1 | `InvalidValue` | `submit` value was zero or negative |
| 2 | `FeedNotRegistered` | the feed isn't registered (or was removed) |
| 3 | `FeederNotAuthorized` | the feeder isn't approved by the admin |
| 4 | `InvalidMinSubmissions` | `set_config` got `min_submissions` of 0 |
| 5 | `InvalidMaxAge` | `set_config` got `max_age` outside 1–86,400 |

The codes are stable; new errors get new numbers.

`get(feed_id)` returns the latest value regardless of age; check its `timestamp` yourself if you use it. Submissions must be positive (`submit` rejects zero and negative values).

---

## Running a Feeder Node

Feeder nodes submit data to the contract once the admin has authorized their address with `add_feeder`. The feeder lives in its own repository — see [pulsar-feeder](https://github.com/pulsar-oracle/pulsar-feeder) for setup instructions.

---

## Supported Data Feeds

| Feed ID | Description | Source |
|---------|-------------|--------|
| `XLM_USD` | XLM/USD spot price | Aggregated from CEXs |
| `BTC_USD` | BTC/USD spot price | Aggregated from CEXs |
| `ETH_USD` | ETH/USD spot price | Aggregated from CEXs |

New feeds can be added by implementing a `FeedAdapter` in [pulsar-feeder](https://github.com/pulsar-oracle/pulsar-feeder).

---

## Roadmap

- [x] Aggregator contract v1 (median aggregation)
- [x] Feeder node with CEX price adapters
- [x] Feeder registration (admin-managed allowlist)
- [ ] Feeder staking contract
- [ ] Slashing for malicious/stale data submissions
- [ ] Web dashboard for feed monitoring
- [ ] Additional feed types (sports, weather, random numbers)
- [ ] Mainnet deployment

---

## Contributing

Contributions are welcome. See [CONTRIBUTING.md](./CONTRIBUTING.md) for how to get started, coding standards, and areas that need help.

## License

MIT — see [LICENSE](./LICENSE).
