#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/destroy_core.wasm ../assets/destroy_core.wasm
ls -lh ../assets/destroy_core.wasm
