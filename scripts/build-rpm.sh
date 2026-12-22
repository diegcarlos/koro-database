#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

if ! command -v cargo-generate-rpm >/dev/null 2>&1; then
    echo "cargo-generate-rpm não encontrado. Instalando..."
    cargo install cargo-generate-rpm
fi

echo "Compilando KORO - Database Studio em modo release..."
cargo build --release -p rust_dbeaver_app

echo "Removendo símbolos de debug do binário..."
if command -v strip >/dev/null 2>&1; then
    strip -s target/release/rust-dbeaver
fi

echo "Gerando pacote RPM..."
cargo generate-rpm -p crates/app

echo ""
echo "Pacote(s) gerado(s) em target/generate-rpm/:"
ls -lh target/generate-rpm/*.rpm
echo ""
echo "Para instalar localmente no Fedora:"
echo "  sudo dnf install ./target/generate-rpm/koro-database-studio-*.rpm"
