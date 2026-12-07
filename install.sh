#!/bin/sh
set -eu

DEFAULT_REPO_URL="https://github.com/mrtibbets/agent-ooo"
VERSION="${AGENT_OOO_VERSION:-latest}"
INSTALL_DIR="${AGENT_OOO_INSTALL_DIR:-}"
BASE_URL="${AGENT_OOO_BASE_URL:-}"
WORK_DIR=""

usage() {
  cat <<'EOF'
Agent OOO Installer

Usage:
  install.sh [options]

Options:
  --version <tag>       Release tag to install (default: latest)
  --install-dir <dir>   Destination directory for binaries
                        (default: /usr/local/bin for root, ~/.local/bin otherwise)
  --base-url <url>      Override release download base URL (mirrors or file://)
  -h, --help            Show this help message and exit

Environment overrides:
  AGENT_OOO_VERSION     Same as --version
  AGENT_OOO_INSTALL_DIR Same as --install-dir
  AGENT_OOO_BASE_URL    Same as --base-url
EOF
}

cleanup() {
  if [ -n "${WORK_DIR:-}" ] && [ -d "$WORK_DIR" ]; then
    rm -rf "$WORK_DIR"
  fi
}
trap cleanup EXIT INT TERM

err() {
  printf 'Error: %s\n' "$*" >&2
}

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    err "required command '$1' was not found in PATH."
    exit 1
  fi
}

is_valid_version() {
  case "$1" in
    "" | *[!abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-]*)
      return 1
      ;;
    *)
      return 0
      ;;
  esac
}

is_hex64() {
  [ "${#1}" -eq 64 ] || return 1
  case "$1" in
    *[!0123456789abcdefABCDEF]*)
      return 1
      ;;
    *)
      return 0
      ;;
  esac
}

compute_sha256() {
  file_path="$1"
  if [ "$SHA_TOOL" = "sha256sum" ]; then
    sha256sum "$file_path" | awk '{print $1}' | tr 'A-F' 'a-f'
  else
    shasum -a 256 "$file_path" | awk '{print $1}' | tr 'A-F' 'a-f'
  fi
}

extract_digest_for_archive() {
  checksum_file="$1"
  target_archive="$2"
  allow_bare="$3"
  awk -v target="$target_archive" -v bare="$allow_bare" '
    {
      sub(/\r$/, "")
      if ($0 == "" || $0 ~ /^[[:space:]]*#/) {
        next
      }
      if (length($1) == 64 && $1 ~ /^[0-9A-Fa-f]+$/) {
        if (NF == 1 && bare == "1") {
          print $1
          exit
        }
        if (NF >= 2) {
          fname = $2
          sub(/^\*/, "", fname)
          sub(/^\.\//, "", fname)
          if (fname == target) {
            print $1
            exit
          }
        }
      }
    }
  ' "$checksum_file" | tr 'A-F' 'a-f'
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    -h|--help)
      usage
      exit 0
      ;;
    --version)
      if [ "$#" -lt 2 ]; then
        err "--version requires an argument."
        exit 1
      fi
      VERSION="$2"
      shift 2
      ;;
    --version=*)
      VERSION="${1#--version=}"
      shift
      ;;
    --install-dir)
      if [ "$#" -lt 2 ]; then
        err "--install-dir requires an argument."
        exit 1
      fi
      INSTALL_DIR="$2"
      shift 2
      ;;
    --install-dir=*)
      INSTALL_DIR="${1#--install-dir=}"
      shift
      ;;
    --base-url)
      if [ "$#" -lt 2 ]; then
        err "--base-url requires an argument."
        exit 1
      fi
      BASE_URL="$2"
      shift 2
      ;;
    --base-url=*)
      BASE_URL="${1#--base-url=}"
      shift
      ;;
    *)
      err "unknown option '$1'. Run with --help for usage."
      exit 1
      ;;
  esac
done

if ! is_valid_version "$VERSION"; then
  err "invalid version '${VERSION}'. Only alphanumeric characters, dots, underscores, and hyphens are allowed."
  exit 1
fi

if [ -z "$INSTALL_DIR" ]; then
  if [ "$(id -u)" -eq 0 ]; then
    INSTALL_DIR="/usr/local/bin"
  else
    if [ -z "${HOME:-}" ]; then
      err "HOME is not set; specify --install-dir or AGENT_OOO_INSTALL_DIR."
      exit 1
    fi
    INSTALL_DIR="${HOME}/.local/bin"
  fi
fi

OS="$(uname -s)"
ARCH="$(uname -m)"
case "${OS}:${ARCH}" in
  Darwin:arm64|Darwin:aarch64)
    ARCHIVE="agent-ooo-aarch64-apple-darwin.tar.gz"
    ;;
  Linux:x86_64|Linux:amd64)
    ARCHIVE="agent-ooo-x86_64-unknown-linux-gnu.tar.gz"
    ;;
  Linux:aarch64|Linux:arm64)
    ARCHIVE="agent-ooo-aarch64-unknown-linux-gnu.tar.gz"
    ;;
  *)
    err "unsupported platform ${OS}/${ARCH}."
    printf 'Supported prebuilt platforms: Darwin/arm64, Linux/x86_64, Linux/aarch64.\n' >&2
    printf 'Install from source with Cargo instead:\n' >&2
    printf '  cargo install --git %s agent-ooo\n' "$DEFAULT_REPO_URL" >&2
    printf '  cargo install --git %s agent-ooo-mcp\n' "$DEFAULT_REPO_URL" >&2
    exit 1
    ;;
esac

require_cmd curl
require_cmd tar

if command -v sha256sum >/dev/null 2>&1; then
  SHA_TOOL="sha256sum"
elif command -v shasum >/dev/null 2>&1; then
  SHA_TOOL="shasum"
else
  err "no SHA-256 verification tool found (requires sha256sum or shasum)."
  exit 1
fi

if [ -z "$BASE_URL" ]; then
  if [ "$VERSION" = "latest" ]; then
    BASE_URL="${DEFAULT_REPO_URL}/releases/latest/download"
  else
    TAG="v${VERSION#v}"
    BASE_URL="${DEFAULT_REPO_URL}/releases/download/${TAG}"
  fi
fi
BASE_URL="${BASE_URL%/}"

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/agent-ooo-install.XXXXXX")"
ARCHIVE_PATH="${WORK_DIR}/${ARCHIVE}"
SHA_PATH="${WORK_DIR}/${ARCHIVE}.sha256"
SUMS_PATH="${WORK_DIR}/SHA256SUMS"
EXTRACT_DIR="${WORK_DIR}/extract"

printf 'Downloading %s/%s...\n' "$BASE_URL" "$ARCHIVE"
if ! curl -fsSL "${BASE_URL}/${ARCHIVE}" -o "$ARCHIVE_PATH"; then
  err "failed to download ${BASE_URL}/${ARCHIVE}."
  exit 1
fi

EXPECTED_SHA=""
if curl -fsSL "${BASE_URL}/${ARCHIVE}.sha256" -o "$SHA_PATH" 2>/dev/null; then
  EXPECTED_SHA="$(extract_digest_for_archive "$SHA_PATH" "$ARCHIVE" "1")"
fi

if [ -z "$EXPECTED_SHA" ]; then
  if curl -fsSL "${BASE_URL}/SHA256SUMS" -o "$SUMS_PATH" 2>/dev/null; then
    EXPECTED_SHA="$(extract_digest_for_archive "$SUMS_PATH" "$ARCHIVE" "0")"
  fi
fi

if [ -z "$EXPECTED_SHA" ] || ! is_hex64 "$EXPECTED_SHA"; then
  err "could not obtain a valid SHA-256 checksum for ${ARCHIVE} from ${BASE_URL}/${ARCHIVE}.sha256 or ${BASE_URL}/SHA256SUMS."
  exit 1
fi

ACTUAL_SHA="$(compute_sha256 "$ARCHIVE_PATH")"
if ! is_hex64 "$ACTUAL_SHA"; then
  err "failed to compute SHA-256 digest for ${ARCHIVE_PATH}."
  exit 1
fi

if [ "$EXPECTED_SHA" != "$ACTUAL_SHA" ]; then
  err "SHA-256 checksum mismatch for ${ARCHIVE}:"
  printf '  expected: %s\n' "$EXPECTED_SHA" >&2
  printf '  actual:   %s\n' "$ACTUAL_SHA" >&2
  exit 1
fi

printf 'Verified SHA-256: %s\n' "$ACTUAL_SHA"

mkdir -p "$EXTRACT_DIR"
tar -xzf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"

for bin in agent-ooo ooo agent-ooo-mcp; do
  if [ ! -f "${EXTRACT_DIR}/${bin}" ]; then
    err "archive ${ARCHIVE} is missing expected binary '${bin}'."
    exit 1
  fi
done

mkdir -p "$INSTALL_DIR"

for bin in agent-ooo ooo agent-ooo-mcp; do
  TMP_BIN="$(mktemp "${INSTALL_DIR}/.${bin}.XXXXXX")"
  if ! cp "${EXTRACT_DIR}/${bin}" "$TMP_BIN" || ! chmod 755 "$TMP_BIN" || ! mv -f "$TMP_BIN" "${INSTALL_DIR}/${bin}"; then
    rm -f "$TMP_BIN"
    err "failed to install '${bin}' into ${INSTALL_DIR}."
    exit 1
  fi
done

printf 'Installed Agent OOO binaries to %s:\n' "$INSTALL_DIR"
for bin in agent-ooo ooo agent-ooo-mcp; do
  printf '  %s/%s\n' "$INSTALL_DIR" "$bin"
done

VERSION_OUTPUT="$("${INSTALL_DIR}/agent-ooo" --version 2>/dev/null || true)"
if [ -n "$VERSION_OUTPUT" ]; then
  printf 'Version: %s\n' "$VERSION_OUTPUT"
fi

case ":${PATH:-}:" in
  *":${INSTALL_DIR}:"*)
    ;;
  *)
    printf '\nNote: %s is not currently in your PATH.\n' "$INSTALL_DIR"
    printf 'Add it to your shell profile:\n'
    printf '  export PATH="%s:$PATH"\n' "$INSTALL_DIR"
    ;;
esac
