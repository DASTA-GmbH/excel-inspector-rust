#!/usr/bin/env bash
# Resolve the public crate in a new project and Cargo home, without registry credentials.
set -euo pipefail
version=$(python3 -I scripts/release.py version)
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir -p "$work/src"
cp examples/price_list.rs "$work/src/main.rs"
cat > "$work/Cargo.toml" <<EOF
[package]
name = "export-consumer"
version = "0.0.0"
edition = "2024"
publish = false
[dependencies]
dasta-excel-inspector = "=$version"
rust_xlsxwriter = "=0.107.0"
EOF
cd "$work"
unset CARGO_REGISTRY_TOKEN CARGO_TARGET_DIR
export CARGO_HOME="$work/cargo"
cargo run
