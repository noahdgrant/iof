#!/usr/bin/env bash
# Builds the example app, with the library and its Android binding compiled from source, as
# target/example.apk, signed with a throwaway debug key. It needs a JDK and the Android SDK
# that ANDROID_HOME names, with the platform and build tools below; no Gradle and no network.
#
#   ANDROID_HOME=~/Android/Sdk connectors/ble-android/example/build-apk.sh
#
# Exits 2 when the SDK is not there, and otherwise as the first tool that fails.
set -euo pipefail
platform=35
build_tools=35.0.0
min_sdk=26
cd "$(dirname "${BASH_SOURCE[0]}")/.."
android="${ANDROID_HOME:-}/platforms/android-$platform/android.jar"
tools="${ANDROID_HOME:-}/build-tools/$build_tools"
if [ ! -f "$android" ] || [ ! -x "$tools/d8" ]; then
  echo "build-apk: set ANDROID_HOME to an Android SDK with platforms;android-$platform and build-tools;$build_tools" >&2
  exit 2
fi
jdk="${JAVA_HOME:+$JAVA_HOME/bin/}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Java 8 against Android's own classes, so a call Android lacks fails here.
mapfile -t sources < <(find src/main/java android example/src -name '*.java' | sort)
"${jdk}javac" -source 8 -target 8 -Xlint:all -Xlint:-options -Xlint:-deprecation -Werror \
  -bootclasspath "$android:$tools/core-lambda-stubs.jar" -d "$work/classes" "${sources[@]}"
mapfile -t classes < <(find "$work/classes" -name '*.class' | sort)
"$tools/d8" --min-api "$min_sdk" --lib "$android" --output "$work" "${classes[@]}"
"$tools/aapt2" compile --dir example/res -o "$work/res.zip"
"$tools/aapt2" link -I "$android" --manifest example/AndroidManifest.xml \
  --min-sdk-version "$min_sdk" --target-sdk-version "$platform" -o "$work/unaligned.apk" "$work/res.zip"
"${jdk}jar" --update --file "$work/unaligned.apk" -C "$work" classes.dex
"$tools/zipalign" -f 4 "$work/unaligned.apk" "$work/aligned.apk"
"${jdk}keytool" -genkeypair -keystore "$work/debug.keystore" -storepass android -keypass android \
  -alias debug -keyalg RSA -keysize 2048 -validity 10000 -dname CN=debug >/dev/null 2>&1
mkdir -p target
"$tools/apksigner" sign --ks "$work/debug.keystore" --ks-pass pass:android \
  --out target/example.apk "$work/aligned.apk"
echo "build-apk: $PWD/target/example.apk"
