#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

cargo test --workspace --locked
cargo check --locked -p nsh-pele --features flowchart,sequence
nsh compat check
(
  cd example
  nsh check
  nsh test
)
cargo publish --workspace --locked --dry-run --allow-dirty
