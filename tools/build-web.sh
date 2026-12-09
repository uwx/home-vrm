#!/usr/bin/env bash
# Build the standalone web bundle.
#
# Produces web/ ready to serve as static files: the wasm module, the page, and
# its data. Nothing here runs a server - the page builds avatars entirely in the
# browser.
#
#   ./tools/build-web.sh
#
# COREDATA.BAR and manifest.json are committed, so no game install is needed.
# config.json is generated from them by the CLI rather than checked in, so it can
# never drift from the manifest it describes.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

if ! command -v wasm-pack >/dev/null 2>&1; then
    echo "wasm-pack not found; install with: cargo install wasm-pack" >&2
    exit 1
fi

for f in web/data/coredata.bar web/data/manifest.json; do
    if [ ! -f "$f" ]; then
        echo "error: $f is missing." >&2
        case "$f" in
            *coredata.bar) echo "       copy it from a retail install: NPIA00010/USRDIR/COREDATA.BAR" >&2 ;;
            *manifest.json) echo "       generate it: pshome-cli manifest <mapped-objects-dir> -o web/data/manifest.json" >&2 ;;
        esac
        exit 1
    fi
done

echo "==> wasm"
# Run inside the crate: wasm-pack's --manifest-path does not accept a workspace
# member that has no [package] of its own at the root.
(cd crates/pshome-wasm && wasm-pack build --release --target web \
    --out-dir ../../web/pkg --no-typescript)

echo "==> config"
# `--web-only` writes the data files and exits instead of binding a port. The
# bundled COREDATA.BAR supplies the presets and the makeup layer list, so the
# game directory is not consulted.
cargo run -q -p pshome-cli -- serve \
    --manifest web/data/manifest.json \
    --out web \
    --web-only

echo "==> done"
du -sh web web/pkg web/data 2>/dev/null || true
echo "serve it with any static server, e.g.  python -m http.server -d web 8080"
