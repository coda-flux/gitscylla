#!/usr/bin/env zsh
set -euo pipefail

cd "$(dirname "$0")"

TARGET="x86_64-pc-windows-msvc"
PROFILE="release"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            TARGET="${2:-x86_64-pc-windows-msvc}"
            shift 2
            ;;
        --debug)
            PROFILE="debug"
            shift
            ;;
        --release)
            PROFILE="release"
            shift
            ;;
        -h|--help)
            echo "Usage: ./build_windows.sh [--target x86_64-pc-windows-msvc|aarch64-pc-windows-msvc] [--release|--debug]"
            echo "  Uses cargo-xwin to cross-compile GitScylla for Windows from macOS."
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
done

if ! command -v cargo-xwin >/dev/null 2>&1; then
    echo "Error: cargo-xwin is not installed. Install it with: cargo install cargo-xwin" >&2
    exit 1
fi

if ! rustup target list --installed | grep -qx "${TARGET}"; then
    echo "==> Installing Rust target ${TARGET}..."
    rustup target add "${TARGET}"
fi

HOST_TRIPLE="$(rustc -vV | awk '/^host:/ { print $2 }')"
RUST_LLVM_BIN="$(rustc --print sysroot)/lib/rustlib/${HOST_TRIPLE}/bin"
if [[ -d "/opt/homebrew/opt/llvm/bin" ]]; then
    export PATH="/opt/homebrew/opt/llvm/bin:${PATH}"
fi
if [[ -d "${RUST_LLVM_BIN}" ]]; then
    export PATH="${RUST_LLVM_BIN}:${PATH}"
fi
if ! command -v llvm-ar >/dev/null 2>&1; then
    echo "==> Installing rustup llvm-tools component for llvm-ar..."
    rustup component add llvm-tools
    export PATH="${RUST_LLVM_BIN}:${PATH}"
fi
if ! command -v llvm-lib >/dev/null 2>&1 && command -v llvm-ar >/dev/null 2>&1; then
    export AR_x86_64_pc_windows_msvc="llvm-ar"
    export AR_aarch64_pc_windows_msvc="llvm-ar"
fi

CARGO_FLAGS=("--locked" "--target" "${TARGET}")
if [[ "${PROFILE}" == "release" ]]; then
    CARGO_FLAGS+=("--release")
fi

echo "==> Cross-compiling GitScylla for Windows (${TARGET}, ${PROFILE}) using cargo-xwin..."
cargo xwin build "${CARGO_FLAGS[@]}"

BIN_PATH="target/${TARGET}/${PROFILE}/GitScylla.exe"
echo "==> Done!"
echo "    Windows binary: $(pwd)/${BIN_PATH}"
