#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
python3 -B -m unittest -v test_bridge
node tests/web.cjs
swiftc -module-cache-path "$tmp/modules" ios/Status.swift tests/ReadingTest.swift -o "$tmp/test"
"$tmp/test"
"$JAVA_HOME/bin/javac" -d "$tmp" android/src/Reading.java tests/ReadingTest.java
"$JAVA_HOME/bin/java" -ea -cp "$tmp" app.minirunner.status.ReadingTest
