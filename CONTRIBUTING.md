# Contributing to Pulsar Contracts

Thank you for your interest in contributing!

## How to Contribute

1. Fork the repository
2. Create a feature branch: `git checkout -b feat/your-feature`
3. Commit your changes: `git commit -m "feat: your feature"`
4. Push and open a Pull Request

## Areas to Contribute

- On-chain aggregation logic in `contracts/`
- Feeder registration, staking and slashing contracts
- Tests and documentation
- Bug fixes and performance improvements

Working on the off-chain feeder node instead? See [pulsar-feeder](https://github.com/pulsar-oracle/pulsar-feeder).

## Development Setup

```bash
rustup target add wasm32v1-none
cargo build --target wasm32v1-none --release   # build the contract wasm
cargo test                                     # unit tests, including one that loads the built wasm
```

Build the wasm before testing: one test runs the release wasm in the Soroban VM, and it's skipped when the file isn't there. CI fails if it is skipped, so run both locally to see what CI sees.

## Code Style

- Run `cargo fmt` and `cargo clippy -- -D warnings` before committing

## Issues

Check open issues for tasks labeled `good first issue` or `help wanted`.
