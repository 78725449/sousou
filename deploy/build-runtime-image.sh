#!/usr/bin/env bash
# Build the runtime image from a locally cross-compiled `sousou` binary.
set -euo pipefail
cd "$(dirname "$0")"

if [ ! -x ./sousou ]; then
  echo "missing ./sousou (copy the locally built Linux binary here first)" >&2
  exit 1
fi

cp /etc/ssl/certs/ca-certificates.crt ./ca-certificates.crt
docker build -f Dockerfile.runtime -t "${IMAGE_TAG:-pjbl-app:latest}" .