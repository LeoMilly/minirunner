#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p minirunner-app
mkdir -p docs/screenshots
for scene in overview setup github limits repositories workers cache priority router; do
  case "$scene" in
    setup) height=480 ;;
    github) height=565 ;;
    repositories) height=420 ;;
    limits) height=440 ;;
    workers) height=350 ;;
    cache) height=445 ;;
    priority) height=665 ;;
    router) height=600 ;;
    overview) height=700 ;;
  esac
  target/debug/minirunner --snap "docs/screenshots/$scene.png" --scene "$scene" --scale 2 --size "980x$height"
done
