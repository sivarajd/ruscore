#!/usr/bin/env bash
# Write the licenses of everything RuScore contains: packaging/notices.sh OUTPUT.html
# Needs cargo-about 0.9.3: cargo install cargo-about --version 0.9.3 --locked --features cli
set -euo pipefail
out=$(realpath -m "$1")
cd "$(dirname "$0")/.."
escape() { sed 's/&/\&amp;/g; s/</\&lt;/g; s/>/\&gt;/g' "$1"; }

fonts=$(mktemp)
trap 'rm -f "$fonts"' EXIT
{
    echo '<h2>Leland and Leland Text fonts</h2><pre>'
    escape crates/ruscore-ui/assets/fonts/Leland-LICENSE.txt
    echo '</pre>'
    # The interface fonts are inside a crate, each with a license file of its own.
    manifest=$(cargo metadata --locked --format-version 1 | python3 -c '
import json, sys
crates = json.load(sys.stdin)["packages"]
print(next(c["manifest_path"] for c in crates if c["name"] == "epaint_default_fonts"))')
    for file in "$(dirname "$manifest")"/fonts/*.txt; do
        echo "<h2>Interface fonts: $(basename "$file" .txt)</h2><pre>"
        escape "$file"
        echo '</pre>'
    done
    echo '<h2>Rust standard library</h2>'
    echo '<p>Copyright (c) The Rust Project Contributors. Used under the MIT License or the Apache'
    echo 'License 2.0, both below. <a href="https://github.com/rust-lang/rust">Source</a></p>'
} >"$fonts"

cargo about generate --locked --fail -c packaging/about.toml \
    --manifest-path crates/ruscore/Cargo.toml packaging/notices.hbs |
    sed -e "/<!-- FONTS -->/{r $fonts" -e 'd}' >"$out"
