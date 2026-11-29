#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

if ! command -v cargo-about >/dev/null 2>&1; then
  echo "error: cargo-about is not installed (cargo install cargo-about --locked)" >&2
  exit 1
fi

cargo about generate about.hbs -o THIRD_PARTY_NOTICES.txt
echo "Generated THIRD_PARTY_NOTICES.txt"