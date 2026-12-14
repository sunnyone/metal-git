#!/bin/sh
# Copies the project's install scripts into this SDK, where setup-base can
# run them. Run it after changing scripts/install-build-deps.sh or
# scripts/install-e2e-deps.sh, and commit the copies.
#
# setup-base runs before the project is mounted, so the scripts have to
# ship with the SDK. Workshop copies links as links, so they are copies.
set -eu

sdk=$(cd "$(dirname "$0")" && pwd)
project=$(cd "$sdk/../.." && pwd)

for script in install-build-deps.sh install-e2e-deps.sh; do
  cp "$project/scripts/$script" "$sdk/$script"
  echo "copied scripts/$script"
done
