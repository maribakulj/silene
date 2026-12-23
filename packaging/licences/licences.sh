#!/bin/sh
# Writes the licences of the libraries that Silene contains. Run it when
# Cargo.lock changes: `licences.sh --check` tells whether it must be.
# Needs cargo-about (cargo install --locked cargo-about --features cli).
set -eu
cd "$(dirname "$0")/../.."
file=crates/silene/licences.txt
new=$(mktemp)
trap 'rm -f "$new"' EXIT
cargo about generate --locked --offline --fail -c packaging/licences/about.toml \
  -m crates/silene/Cargo.toml packaging/licences/licences.hbs -o "$new"
tr -d "\r" <"$new" >"$new.lf"
mv "$new.lf" "$new"
if [ "${1:-}" = --check ]; then
  cmp "$new" "$file" || {
    echo "$file is not up to date: run packaging/licences/licences.sh" >&2
    exit 1
  }
else
  cat "$new" >"$file"
fi
