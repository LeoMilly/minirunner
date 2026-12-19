#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p minirunner-app
mkdir -p docs/screenshots
for scene in overview setup github limits workers cache router; do
  case "$scene" in
    setup) height=480 ;;
    github|limits) height=440 ;;
    workers) height=350 ;;
    cache) height=445 ;;
    router) height=510 ;;
    overview) height=556 ;;
  esac
  target/debug/minirunner --snap "docs/screenshots/$scene.png" --scene "$scene" --scale 2 --size "980x$height"
done
