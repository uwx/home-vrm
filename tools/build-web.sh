#!/usr/bin/env bash
# Build the standalone web bundle.
#
# Produces web/ ready to serve as static files: the wasm module, the page, and
# the two datasets that are not on HuggingFace. Nothing here runs a server - the
# page builds avatars entirely in the browser.
#
#   ./tools/build-web.sh [COREDATA.BAR]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

cargo=(cargo)
if ! command -v wasm-pack >/dev/null 2>&1; then
    echo "wasm-pack not found; install with: cargo install wasm-pack" >&2
    exit 1
fi

echo "==> wasm"
wasm-pack build --release --target web --out-dir ../../web/pkg --no-typescript \
    --manifest-path crates/pshome-wasm/Cargo.toml

# COREDATA.BAR carries the character presets and the makeup masks. It is not on
# the depot, so the bundle must ship it.
coredata="${1:-I:/Home/NPIA00010/USRDIR/COREDATA.BAR}"
if [ -f "$coredata" ]; then
    echo "==> coredata"
    cp "$coredata" web/data/coredata.bar
else
    echo "warning: $coredata not found; presets and makeup will be unavailable" >&2
    echo "         pass the path as the first argument to include it" >&2
fi

# The catalogue manifest and the per-gender config are generated from the game's
# own XML, so they are produced by the CLI rather than checked in at full size.
if [ ! -f web/data/manifest.json ]; then
    echo "error: web/data/manifest.json missing." >&2
    echo "       generate it with: pshome-cli manifest <mapped-objects-dir> -o web/data/manifest.json" >&2
    exit 1
fi
if [ ! -f web/data/config.json ]; then
    echo "error: web/data/config.json missing." >&2
    echo "       generate it with: pshome-cli serve --manifest web/data/manifest.json" >&2
    echo "       --game-dir <USRDIR> --out web (it writes data/config.json), then stop it" >&2
    exit 1
fi

echo "==> done"
du -sh web web/pkg web/data 2>/dev/null || true
echo "serve it with any static server, e.g.  python -m http.server -d web 8080"
