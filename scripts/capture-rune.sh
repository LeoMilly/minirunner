#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked -p minirunner-app
mkdir -p docs/screenshots

# The native views use sample data and never start the supervisor. Keep the
# language and theme independent of the developer's macOS preferences.
capture_rune_scene() {
  local scene="$1" height="$2" language="$3" appearance="$4" name="$5"
  MINIRUNNER_SNAPSHOT_LANG="$language" MINIRUNNER_SNAPSHOT_THEME="$appearance" \
    "${CARGO_TARGET_DIR:-target}/debug/minirunner" --snap "docs/screenshots/$name.png" --scene "$scene" \
      --scale 2 --size "980x$height"
}

for scene in overview setup github limits repositories workers cache priority router router-existing; do
  case "$scene" in
    setup|limits) height=620 ;;
    github) height=660 ;;
    workers|repositories) height=540 ;;
    cache) height=700 ;;
    priority) height=600 ;;
    router) height=610 ;;
    router-existing) height=690 ;;
    overview) height=670 ;;
  esac
  capture_rune_scene "$scene" "$height" en dark "$scene"
done
capture_rune_scene cache 700 ko light cache-ko
capture_rune_scene overview 670 ko dark overview-ko
capture_rune_scene setup 620 ko light setup-ko
capture_rune_scene setup-orbstack 620 ko light setup-orbstack-ko
capture_rune_scene overview-retry 670 ko light overview-retry-ko
capture_rune_scene github 660 ko light github-ko
capture_rune_scene github-fixed 620 ko light github-fixed-ko
capture_rune_scene github-fixed 620 en dark github-fixed
capture_rune_scene fixed-review 620 ko light fixed-review-ko
capture_rune_scene fixed-review 620 en dark fixed-review
capture_rune_scene fixed-active 640 ko light fixed-active-ko
capture_rune_scene fixed-org 620 ko light fixed-org-ko
capture_rune_scene fixed-org 620 en dark fixed-org
capture_rune_scene fixed-repos-review 620 ko light fixed-repos-review-ko
capture_rune_scene fixed-projects 560 ko light fixed-projects-ko
capture_rune_scene fixed-projects 560 en dark fixed-projects
capture_rune_scene github-private-install 620 ko light github-private-install-ko
capture_rune_scene github-auto 690 ko dark github-auto-ko
capture_rune_scene router 620 ko light router-ko
capture_rune_scene router-existing 680 ko dark router-existing-ko
capture_rune_scene router-auto 690 ko light router-auto-ko
capture_rune_scene priority-auto 570 ko light priority-auto-ko
capture_rune_scene pool 670 ko light pool-ko
capture_rune_scene pool 670 en dark pool
capture_rune_scene pool-ci 560 ko dark pool-ci-ko
capture_rune_scene github-pool 730 ko light github-pool-ko
capture_rune_scene github-shared 670 ko light github-shared-ko
capture_rune_scene github-device 620 ko dark github-device-ko
capture_rune_scene github-link 670 ko light github-link-ko
capture_rune_scene github-public 620 ko light github-public-ko
capture_rune_scene github-accounts 620 ko dark github-accounts-ko
capture_rune_scene github-select 620 ko light github-select-ko
capture_rune_scene github-publisher 670 ko light github-publisher-ko
capture_rune_scene github-install 620 ko light github-install-ko
