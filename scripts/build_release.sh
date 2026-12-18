#!/usr/bin/env bash
# Run in Git Bash. Keep failed builds and their logs for diagnosis.
set -euo pipefail
_repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source "$_repo_root/scripts/env.sh"
cd "$OURVIDEO_ROOT"
export TMPDIR="$OURVIDEO_CACHE_DIR" TEMP="$OURVIDEO_CACHE_DIR" TMP="$OURVIDEO_CACHE_DIR"
export OURVIDEO_DESKTOP_TEST_PORT=47580 OURVIDEO_NODE_TEST_PORT=47582
unset OURVIDEO_TEST_BAKER_PORT
logs="$OURVIDEO_ROOT/_work/logs"
mkdir -p "$logs" "$OURVIDEO_CACHE_DIR"
export CARGO_TARGET_DIR="$OURVIDEO_CACHE_DIR/stage5-target"
release="$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release"
if [[ ! -d packages/baker-pool/node_modules ]]; then
  (cd packages/baker-pool && npm ci) > "$logs/stage5-npm-ci.log" 2>&1
fi
bash crates/ourvideo-ofx-cpp/build.sh
cmake --build "$OURVIDEO_CACHE_DIR/ofx/build" --clean-first --parallel 3 --verbose > "$logs/stage5-ofx.log" 2>&1
grep -q -- '-O3' "$logs/stage5-ofx.log"
cargo build --release --workspace > "$logs/stage5-release-build.log" 2>&1
if grep -iE '(^warning:|warning\[|: warning:)' "$logs/stage5-release-build.log" "$logs/stage5-ofx.log"; then
  exit 1
fi
cargo test --release -p ourvideo-cli --test stage5_stress -- --nocapture > "$logs/stage5-stress.log" 2>&1
cargo test --release --workspace > "$logs/stage5-release-tests.log" 2>&1
(cd packages/baker-pool && npm run check && npm test) > "$logs/stage5-baker-tests.log" 2>&1

# Only the allowlisted deliverables enter a new staging directory.
stage=$(mktemp -d "$OURVIDEO_CACHE_DIR/package-XXXXXXXX")
mkdir -p "$stage"/{ofx,assets/branding,baker-pool/src,skills/ourvideo-motion-director}
cp "$release"/{ourvideo,ourvideo-cli,ourvideo-mcp}.exe "$stage/"
cp "$OURVIDEO_CACHE_DIR"/ofx/{ourvideo_ofx_bridge.dll,ov_film_grain.ofx,ov_chromatic_aberration.ofx} "$stage/ofx/"
cp assets/branding/{ourvideo.ico,ovproj.ico,ourvideo.svg,ourvideo-256.png} "$stage/assets/branding/"
cp packages/baker-pool/{package.json,tsconfig.json,README.md} "$stage/baker-pool/"
cp packages/baker-pool/src/*.ts "$stage/baker-pool/src/"
cp skills/ourvideo-motion-director/{SKILL.md,rules.json} "$stage/skills/ourvideo-motion-director/"
cp README.md "$stage/"
sed 's/$/\r/' scripts/launch-ourvideo.bat > "$stage/launch-ourvideo.bat"
python -B scripts/release_smoke.py "$stage" > "$logs/stage5-release-smoke.log" 2>&1
cat "$logs/stage5-metrics.json"
