#!/usr/bin/env bash
# Run from the root of the prelude checkout on the Mac:
#   ./raspberry-pi/build-on-mac.sh
# Produces raspberry-pi/out/preluded (aarch64 Linux).
set -euo pipefail
cd "$(dirname "$0")/.."

docker build -t prelude-pi-build -f raspberry-pi/Dockerfile.build raspberry-pi
docker run --rm --platform linux/arm64 \
    -v "$PWD":/src \
    -v prelude-pi-cargo:/root/.cargo/registry \
    -v prelude-pi-target:/src/target \
    prelude-pi-build \
    bash -c 'cargo build --release -p preluded --features raspberry-pi \
             && mkdir -p raspberry-pi/out \
             && cp target/release/preluded raspberry-pi/out/preluded'
echo "Built raspberry-pi/out/preluded"
