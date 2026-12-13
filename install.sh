#!/bin/sh
# Install func-grep.
#
#   curl -fsSL https://raw.githubusercontent.com/Shun0212/func-grep/main/install.sh | sh
#
# Tries, in order:
#   1. a prebuilt binary from the latest GitHub Release (no toolchain needed),
#      downloaded with curl, or with the gh CLI when the repository is private;
#   2. building the Rust version with cargo;
#   3. installing the Python version with uv.
#
# Environment:
#   FUNC_GREP_VARIANT      binary | rust | python   (default: try them in that order)
#   FUNC_GREP_VERSION      release tag for the binary, e.g. v0.1.0 (default: latest)
#   FUNC_GREP_INSTALL_DIR  where the binary goes (default: ~/.local/bin)
#   FUNC_GREP_GITHUB       owner/repo (default: Shun0212/func-grep)
#   FUNC_GREP_REF          branch or tag to build from source (default: main)
#
# Source builds fetch with plain `git clone` rather than `cargo install --git` or
# `uv tool install git+...`: the repository uses SHA-256 object IDs, which those tools
# cannot fetch.
set -eu

GITHUB="${FUNC_GREP_GITHUB:-Shun0212/func-grep}"
REPO="https://github.com/$GITHUB.git"
REF="${FUNC_GREP_REF:-main}"
VERSION="${FUNC_GREP_VERSION:-latest}"
VARIANT="${FUNC_GREP_VARIANT:-auto}"
INSTALL_DIR="${FUNC_GREP_INSTALL_DIR:-$HOME/.local/bin}"

say() { printf 'func-grep: %s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

TMP="$(mktemp -d 2>/dev/null || mktemp -d -t func-grep)"
trap 'rm -rf "$TMP"' EXIT INT TERM

target() {
  os="$(uname -s)"
  arch="$(uname -m)"
  case "$os/$arch" in
    Darwin/arm64) echo aarch64-apple-darwin ;;
    Darwin/x86_64) echo x86_64-apple-darwin ;;
    Linux/x86_64) echo x86_64-unknown-linux-musl ;;
    Linux/aarch64 | Linux/arm64) echo aarch64-unknown-linux-musl ;;
    *) return 1 ;;
  esac
}

# fetch FILE: download a release asset into $TMP. curl works for public repositories;
# gh uses your GitHub login, so it also works for private ones.
fetch() {
  if [ "$VERSION" = latest ]; then
    url="https://github.com/$GITHUB/releases/latest/download/$1"
  else
    url="https://github.com/$GITHUB/releases/download/$VERSION/$1"
  fi
  if has curl && curl -fsSL -o "$TMP/$1" "$url" 2>/dev/null; then
    return 0
  fi
  if has gh && gh auth status >/dev/null 2>&1; then
    tag=""
    [ "$VERSION" = latest ] || tag="$VERSION"
    # shellcheck disable=SC2086
    gh release download $tag --repo "$GITHUB" --pattern "$1" --dir "$TMP" --clobber \
      >/dev/null 2>&1 && return 0
  fi
  return 1
}

sha256() {
  if has sha256sum; then sha256sum "$1" | cut -d' ' -f1
  elif has shasum; then shasum -a 256 "$1" | cut -d' ' -f1
  else return 1
  fi
}

install_binary() {
  t="$(target)" || { say "no prebuilt binary for $(uname -s)/$(uname -m)"; return 1; }
  asset="func-grep-$t.tar.gz"
  say "downloading $asset ($VERSION)"
  fetch "$asset" || { say "could not download a prebuilt binary"; return 1; }
  if fetch SHA256SUMS; then
    want="$(grep " $asset\$" "$TMP/SHA256SUMS" | cut -d' ' -f1)"
    got="$(sha256 "$TMP/$asset" || true)"
    if [ -n "$got" ] && [ "$want" != "$got" ]; then
      die "checksum mismatch for $asset"
    fi
  fi
  tar -xzf "$TMP/$asset" -C "$TMP"
  mkdir -p "$INSTALL_DIR"
  # Install via a temporary name so a running func-grep is never half-written.
  cp "$TMP/func-grep-$t/func-grep" "$INSTALL_DIR/.func-grep.new"
  chmod 755 "$INSTALL_DIR/.func-grep.new"
  mv -f "$INSTALL_DIR/.func-grep.new" "$INSTALL_DIR/func-grep"
  BIN="$INSTALL_DIR"
}

clone_source() {
  has git || die "git is required to build from source"
  say "downloading source $REPO ($REF)"
  git clone --quiet --depth 1 --branch "$REF" "$REPO" "$TMP/src" || die "could not clone $REPO"
}

install_rust() {
  has cargo || return 1
  clone_source
  say "building the Rust version (takes about a minute the first time)"
  cargo install --quiet --locked --force --path "$TMP/src/rust"
  BIN="${CARGO_INSTALL_ROOT:-${CARGO_HOME:-$HOME/.cargo}}/bin"
}

install_python() {
  has uv || return 1
  clone_source
  say "installing the Python version"
  uv tool install --quiet --force "$TMP/src"
  BIN="$(uv tool dir --bin 2>/dev/null || echo "$HOME/.local/bin")"
}

case "$VARIANT" in
  auto)
    install_binary || install_rust || install_python ||
      die "no prebuilt binary for this system, and neither cargo (https://rustup.rs) nor uv (https://docs.astral.sh/uv/) to build one" ;;
  binary) install_binary || die "could not install a prebuilt binary" ;;
  rust) install_rust || die "cargo not found (https://rustup.rs)" ;;
  python) install_python || die "uv not found (https://docs.astral.sh/uv/)" ;;
  *) die "FUNC_GREP_VARIANT must be binary, rust or python, not '$VARIANT'" ;;
esac

say "installed $("$BIN/func-grep" --version) to $BIN"
case ":$PATH:" in
  *":$BIN:"*) ;;
  *) say "note: $BIN is not on your PATH; add it to use the func-grep command" ;;
esac
