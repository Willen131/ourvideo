#!/usr/bin/env bash
set -euo pipefail
_repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
source "$_repo_root/scripts/env.sh"
cd "$OURVIDEO_ROOT"
export TMPDIR="$OURVIDEO_CACHE_DIR" TMP="$OURVIDEO_CACHE_DIR" TEMP="$OURVIDEO_CACHE_DIR"
dir="$OURVIDEO_CACHE_DIR/ofx/build"
log="$OURVIDEO_ROOT/_work/logs/lane-a-ofx.log"
mkdir -p "$dir" "$OURVIDEO_ROOT/_work/logs"
cmake -G "MinGW Makefiles" -S crates/ourvideo-ofx-cpp -B "$dir" -DCMAKE_CXX_COMPILER=g++ -DCMAKE_BUILD_TYPE=Release >"$log" 2>&1
cmake --build "$dir" --parallel 3 >>"$log" 2>&1
