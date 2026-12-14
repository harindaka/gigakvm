#!/usr/bin/env bash
# Build gigakvm with Rust from Docker so the host does not need cargo installed.
set -euo pipefail

cd "$(dirname "$0")"

IMAGE="${RUST_IMAGE:-rust:1-slim}"
CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/gigakvm/cargo"
mkdir -p "$CACHE_DIR"

docker run --rm \
  --user "$(id -u):$(id -g)" \
  -e HOME=/tmp \
  -e CARGO_HOME=/cache \
  -e CARGO_TARGET_DIR=/app/target \
  -v "$PWD":/app:z \
  -v "$CACHE_DIR":/cache:z \
  -w /app \
  "$IMAGE" \
  cargo build --release "$@"

cp target/release/gigakvm ./gigakvm
chmod +x ./gigakvm
echo "Built $PWD/gigakvm"
