#!/usr/bin/env bash
# Run from the root of the prelude checkout on the Mac:
#   ./orange-pi/build-on-mac.sh
# Produces orange-pi/out/preluded (aarch64 Linux, Debian 12).
set -euo pipefail
cd "$(dirname "$0")/.."

docker build -t prelude-orangepi-build -f orange-pi/Dockerfile.build orange-pi
docker run --rm --platform linux/arm64 \
    -v "$PWD":/src \
    -v prelude-orangepi-cargo:/root/.cargo/registry \
    -v prelude-orangepi-target:/src/target \
    prelude-orangepi-build \
    bash -c 'cargo build --release -p preluded --features orange-pi \
             && mkdir -p orange-pi/out \
             && cp target/release/preluded orange-pi/out/preluded'
echo "Built orange-pi/out/preluded"
