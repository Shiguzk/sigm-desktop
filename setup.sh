#!/usr/bin/env bash
# Inicializa dependencias de SIGM Desktop 0.5.0 (Rust).
set -euo pipefail

cd "$(dirname "$0")"

for cmd in cargo rustc; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "Falta $cmd en PATH. Instala Rust 1.95+ con rustup antes de continuar." >&2
    exit 1
  fi
done

echo "==> Descargando dependencias Rust (cargo fetch --locked)"
cargo fetch --locked

cat <<'MSG'

Listo. Siguientes pasos:
  cargo run -p sigm-app
  cargo test --workspace --locked
  cargo build --release --workspace --locked
MSG