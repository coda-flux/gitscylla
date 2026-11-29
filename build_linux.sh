#!/usr/bin/env zsh
set -euo pipefail

cd "$(dirname "$0")"

ARCH="arm64"
PROFILE="release"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --arch)
            ARCH="${2:-arm64}"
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
            echo "Usage: ./build_linux.sh [--arch arm64|amd64] [--release|--debug]"
            echo "  Defaults to native Apple Silicon (--arch arm64) and --release."
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
done

case "${ARCH}" in
    arm64|aarch64)
        DOCKER_PLATFORM="linux/arm64"
        TARGET_TRIPLE="aarch64-unknown-linux-gnu"
        OUT_SUBDIR="linux-arm64"
        ;;
    amd64|x86_64)
        DOCKER_PLATFORM="linux/amd64"
        TARGET_TRIPLE="x86_64-unknown-linux-gnu"
        OUT_SUBDIR="linux-amd64"
        ;;
    *)
        echo "Unsupported arch '${ARCH}'. Use 'arm64' or 'amd64'." >&2
        exit 1
        ;;
esac

if ! command -v docker >/dev/null 2>&1; then
    echo "Error: docker is not installed or not in PATH." >&2
    exit 1
fi
if ! docker info >/dev/null 2>&1; then
    echo "Error: Docker daemon is not running. Start Docker Desktop (or OrbStack/Colima) and retry." >&2
    exit 1
fi

IMAGE_TAG="gitscylla-linux-builder:${ARCH}"
echo "==> Building Docker image ${IMAGE_TAG} (${DOCKER_PLATFORM})..."
docker build --platform "${DOCKER_PLATFORM}" -f Dockerfile.linux -t "${IMAGE_TAG}" .

CARGO_FLAGS=("--locked")
if [[ "${PROFILE}" == "release" ]]; then
    CARGO_FLAGS+=("--release")
fi

OUT_DIR="target/${OUT_SUBDIR}/${PROFILE}"
mkdir -p "${OUT_DIR}"

echo "==> Compiling GitScylla for ${TARGET_TRIPLE} (${PROFILE})..."
docker run --rm \
    --platform "${DOCKER_PLATFORM}" \
    -v "$(pwd)":/workspace \
    -v "gitscylla-cargo-registry-${ARCH}":/usr/local/cargo/registry \
    -v "gitscylla-cargo-git-${ARCH}":/usr/local/cargo/git \
    -v "gitscylla-linux-target-${ARCH}":/cargo-target \
    -e CARGO_TARGET_DIR=/cargo-target \
    -w /workspace \
    "${IMAGE_TAG}" \
    sh -c "cargo build ${CARGO_FLAGS[*]} && cp /cargo-target/${PROFILE}/GitScylla /workspace/${OUT_DIR}/GitScylla"

echo "==> Done!"
echo "    Linux binary: $(pwd)/${OUT_DIR}/GitScylla"
