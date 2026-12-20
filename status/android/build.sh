#!/bin/bash
# Offline unsigned APK. No keystore, Gradle, downloads, adb or emulator.
set -euo pipefail
: "${JAVA_HOME:?Set JAVA_HOME to a JDK 21 directory}" "${ANDROID_HOME:?Set ANDROID_HOME to your Android SDK}"
out=${1:?Supply a new absolute output directory}
[[ "$out" == /* && ! -e "$out" ]] || { echo "Use a new absolute directory"; exit 2; }
cd "$(dirname "$0")"
export PATH="$JAVA_HOME/bin:$PATH"
tools="$ANDROID_HOME/build-tools/36.0.0"
api="$ANDROID_HOME/platforms/android-36/android.jar"
mkdir -p "$out"/{classes,generated,dex}
"$tools/aapt2" compile --dir res -o "$out/res.zip"
"$tools/aapt2" link -I "$api" --manifest AndroidManifest.xml --java "$out/generated" -o "$out/unsigned.apk" "$out/res.zip"
javac --release 17 -cp "$api" -d "$out/classes" "$out/generated/app/minirunner/status/R.java" src/*.java
jar cf "$out/classes.jar" -C "$out/classes" .
"$tools/d8" --lib "$api" --min-api 26 --output "$out/dex" "$out/classes.jar"
(cd "$out/dex" && zip -q "$out/unsigned.apk" classes.dex)
"$tools/zipalign" 4 "$out/unsigned.apk" "$out/MiniStatus-unsigned.apk"
"$tools/zipalign" -c 4 "$out/MiniStatus-unsigned.apk"
