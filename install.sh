#!/bin/sh
# Install func-grep.
#
#   curl -fsSL https://raw.githubusercontent.com/Shun0212/func-grep/main/install.sh | sh
#
# Builds the Rust version with cargo when available (installs to ~/.cargo/bin);
# otherwise installs the Python version with uv (installs to ~/.local/bin).
#
# Environment:
#   FUNC_GREP_REPO     git URL to install from (default: the GitHub repository)
#   FUNC_GREP_REF      branch or tag (default: main)
#   FUNC_GREP_VARIANT  "rust" or "python" to force one version
#
# The source is fetched with plain `git clone` rather than `cargo install --git` or
# `uv tool install git+...`: the repository uses SHA-256 object IDs, which those
# tools cannot fetch.
set -eu

REPO="${FUNC_GREP_REPO:-https://github.com/Shun0212/func-grep.git}"
REF="${FUNC_GREP_REF:-main}"
VARIANT="${FUNC_GREP_VARIANT:-auto}"

say() { printf 'func-grep: %s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

has git || die "git is required"

case "$VARIANT" in
  auto)
    if has cargo; then VARIANT=rust
    elif has uv; then VARIANT=python
    else
      die "needs cargo (https://rustup.rs) or uv (https://docs.astral.sh/uv/) to build"
    fi ;;
  rust) has cargo || die "cargo not found (https://rustup.rs)" ;;
  python) has uv || die "uv not found (https://docs.astral.sh/uv/)" ;;
  *) die "FUNC_GREP_VARIANT must be rust or python, not '$VARIANT'" ;;
esac

TMP="$(mktemp -d 2>/dev/null || mktemp -d -t func-grep)"
trap 'rm -rf "$TMP"' EXIT INT TERM

say "downloading $REPO ($REF)"
git clone --quiet --depth 1 --branch "$REF" "$REPO" "$TMP/src" ||
  die "could not clone $REPO"

if [ "$VARIANT" = rust ]; then
  say "building the Rust version (takes about a minute the first time)"
  cargo install --quiet --locked --force --path "$TMP/src/rust"
  BIN="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin"
else
  say "installing the Python version"
  uv tool install --quiet --force "$TMP/src"
  BIN="$(uv tool dir --bin 2>/dev/null || echo "$HOME/.local/bin")"
fi

say "installed $("$BIN/func-grep" --version) to $BIN"
case ":$PATH:" in
  *":$BIN:"*) ;;
  *) say "note: $BIN is not on your PATH; add it to use the func-grep command" ;;
esac
