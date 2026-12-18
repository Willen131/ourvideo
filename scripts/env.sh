#!/usr/bin/env bash
# Optional workspace-isolated toolchain environment helper.
_ourvideo_posix="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
_ourvideo_win="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && (pwd -W 2>/dev/null || pwd))"
export OURVIDEO_ROOT="${OURVIDEO_ROOT:-$_ourvideo_win}"
if [[ -d "$_ourvideo_posix/_toolchain/rustup" ]]; then
  export RUSTUP_HOME="${RUSTUP_HOME:-$OURVIDEO_ROOT/_toolchain/rustup}"
fi
if [[ -d "$_ourvideo_posix/_toolchain/cargo" ]]; then
  export CARGO_HOME="${CARGO_HOME:-$OURVIDEO_ROOT/_toolchain/cargo}"
  export PATH="$_ourvideo_posix/_toolchain/cargo/bin:$PATH"
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$OURVIDEO_ROOT/_cache/target}"
export OURVIDEO_CACHE_DIR="${OURVIDEO_CACHE_DIR:-$OURVIDEO_ROOT/_cache}"
export NPM_CONFIG_CACHE="${NPM_CONFIG_CACHE:-$OURVIDEO_ROOT/_cache/npm}"
export PNPM_STORE_DIR="${PNPM_STORE_DIR:-$OURVIDEO_ROOT/_cache/pnpm}"
if [[ -d "/c/mingw64/bin" ]]; then
  export PATH="/c/mingw64/bin:$PATH"
fi
