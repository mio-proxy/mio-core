#!/usr/bin/env bash
set -euo pipefail

APP=""
ABI="arm64-v8a"
OUT_DIR=""
VERSION_OVERRIDE=""
EXTRA_LIB=""
SKIP_CORE_BUILD=0

while [ $# -gt 0 ]; do
  case "$1" in
    --app) APP="$2"; shift 2 ;;
    --abi) ABI="$2"; shift 2 ;;
    --out-dir) OUT_DIR="$2"; shift 2 ;;
    --version) VERSION_OVERRIDE="$2"; shift 2 ;;
    --extra-lib) EXTRA_LIB="$2"; shift 2 ;;
    --skip-core-build) SKIP_CORE_BUILD=1; shift ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

if [[ "$APP" != "miobox" && "$APP" != "miocat" ]]; then
  echo "Usage: $0 --app miobox|miocat [--abi arm64-v8a|armeabi-v7a|x86_64] [--out-dir <dir>] [--version <ver>] [--extra-lib <path>] [--skip-core-build]" >&2
  exit 1
fi

if [[ "$ABI" != "arm64-v8a" && "$ABI" != "armeabi-v7a" && "$ABI" != "x86_64" ]]; then
  echo "Unsupported ABI: $ABI" >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ANDROID_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
MIO_CORE_DIR="$(cd "$ANDROID_DIR/.." && pwd)"
WORKSPACE_ROOT="$(cd "$MIO_CORE_DIR/.." && pwd)"
APP_DIR="$WORKSPACE_ROOT/$APP"

if [ ! -d "$APP_DIR" ]; then
  echo "App directory not found: $APP_DIR" >&2
  exit 1
fi

if [ -z "$OUT_DIR" ]; then
  OUT_DIR="$APP_DIR/dist/android"
fi
mkdir -p "$OUT_DIR"

ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [ -z "$ANDROID_HOME" ] || [ ! -d "$ANDROID_HOME" ]; then
  echo "ANDROID_HOME is not set or missing" >&2
  exit 1
fi

if [ -z "${JAVA_HOME:-}" ]; then
  JAVA_HOME="$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")"
fi

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  if [ -d "$ANDROID_HOME/ndk" ]; then
    NDK_LATEST="$(ls -1 "$ANDROID_HOME/ndk" | sort -V | tail -n 1)"
    ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$NDK_LATEST"
  else
    echo "ANDROID_NDK_HOME not found under $ANDROID_HOME/ndk" >&2
    exit 1
  fi
fi

BT_DIR="$(ls -1 "$ANDROID_HOME/build-tools" | sort -V | tail -n 1)"
BT="$ANDROID_HOME/build-tools/$BT_DIR"
PLAT_DIR="$(ls -1 "$ANDROID_HOME/platforms" | grep '^android-' | sort -V | tail -n 1)"
ANDROID_JAR="$ANDROID_HOME/platforms/$PLAT_DIR/android.jar"
TARGET_SDK="${PLAT_DIR#android-}"
MIN_SDK=26

AAPT2="$BT/aapt2"
ZIPALIGN="$BT/zipalign"
APKSIGNER="$BT/apksigner"
D8_JAR="$BT/lib/d8.jar"

HOST_TAG="linux-x86_64"
LLVM_BIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$HOST_TAG/bin"
GOARM_VAL=""
if [ "$ABI" = "arm64-v8a" ]; then
  RUST_TARGET="aarch64-linux-android"
  GOARCH="arm64"
  CLANG_TARGET="aarch64-linux-android26"
elif [ "$ABI" = "armeabi-v7a" ]; then
  RUST_TARGET="armv7-linux-androideabi"
  GOARCH="arm"
  GOARM_VAL="7"
  CLANG_TARGET="armv7a-linux-androideabi26"
else
  RUST_TARGET="x86_64-linux-android"
  GOARCH="amd64"
  CLANG_TARGET="x86_64-linux-android26"
fi
CLANG="$LLVM_BIN/${CLANG_TARGET}-clang"
CLANGXX="$LLVM_BIN/${CLANG_TARGET}-clang++"

export ANDROID_HOME ANDROID_NDK_HOME JAVA_HOME
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$PATH"
export "CC_${RUST_TARGET//-/_}=$CLANG"
export "CXX_${RUST_TARGET//-/_}=$CLANGXX"
export "AR_${RUST_TARGET//-/_}=$LLVM_BIN/llvm-ar"
export "CARGO_TARGET_$(echo "$RUST_TARGET" | tr '[:lower:]-' '[:upper:]_')_LINKER=$CLANG"
export "BINDGEN_EXTRA_CLANG_ARGS_${RUST_TARGET//-/_}=--target=${CLANG_TARGET} --sysroot=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$HOST_TAG/sysroot -D__ANDROID_API__=26"

APP_NAME="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["name"])' "$APP_DIR/nsh.json")"
PACKAGE_ID="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$APP_DIR/nsh.json")"
APP_VERSION="${VERSION_OVERRIDE:-$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "$APP_DIR/nsh.json")}"
BUILD_CODE="$(python3 -c 'import json,sys; v=int(json.load(open(sys.argv[1])).get("build",1)); print(v if v>0 else 1)' "$APP_DIR/nsh.json")"

echo "==> Building libmio_vpn.so ($ABI / $RUST_TARGET)"
(
  cd "$ANDROID_DIR/mio-vpn-jni"
  cargo build --release --target "$RUST_TARGET"
)
VPN_JNI_SO="$ANDROID_DIR/mio-vpn-jni/target/$RUST_TARGET/release/libmio_vpn.so"
if [ ! -f "$VPN_JNI_SO" ]; then
  echo "Missing libmio_vpn.so at $VPN_JNI_SO" >&2
  exit 1
fi

CORE_LIB="$EXTRA_LIB"
CORE_META=""
if [ "$SKIP_CORE_BUILD" -eq 0 ] && [ -z "$CORE_LIB" ]; then
  if [ "$APP" = "miobox" ]; then
    echo "==> Building libmio_singbox.so ($ABI)"
    CORE_OUT="$ANDROID_DIR/go-singbox/dist/$ABI"
    mkdir -p "$CORE_OUT"
    (
      cd "$ANDROID_DIR/go-singbox"
      env GOOS=android GOARCH="$GOARCH" ${GOARM_VAL:+GOARM="$GOARM_VAL"} CGO_ENABLED=1 CC="$CLANG" \
        go build -mod=mod -buildmode=c-shared -trimpath \
        -tags "with_gvisor,with_quic,with_dhcp,with_wireguard,with_utls,with_clash_api,badlinkname,tfogo_checklinkname0" \
        -ldflags="-checklinkname=0 -s -w -buildid= -X github.com/sagernet/sing-box/constant.Version=1.14.11 -extldflags '-Wl,-soname,libmio_singbox.so'" \
        -o "$CORE_OUT/libmio_singbox.so" .
    )
    CORE_LIB="$CORE_OUT/libmio_singbox.so"
    CORE_META='{"name":"sing-box","version":"1.14.11","lib":"libmio_singbox.so"}'
  else
    echo "==> Building libconcord.so ($ABI)"
    CONCORD_SRC="$ANDROID_DIR/rust-concord/.src"
    if [ ! -f "$CONCORD_SRC/bins/android/Cargo.toml" ]; then
      mkdir -p "$(dirname "$CONCORD_SRC")"
      git clone --depth 1 https://github.com/concord-net/concord.git "$CONCORD_SRC"
    fi
    CORE_OUT="$ANDROID_DIR/rust-concord/dist/$ABI"
    mkdir -p "$CORE_OUT"
    (
      cd "$CONCORD_SRC"
      export ANDROID_NDK="$ANDROID_NDK_HOME"
      export ANDROID_ABI="$ABI"
      export ANDROID_PLATFORM="android-26"
      if [ "$ABI" = "armeabi-v7a" ]; then
        export ANDROID_ARM_NEON="TRUE"
      fi
      TOOLCHAIN_WRAPPER="$CONCORD_SRC/mio-android-${ABI}.cmake"
      {
        echo "set(ANDROID_ABI \"${ABI}\")"
        echo 'set(ANDROID_PLATFORM "android-26")'
        if [ "$ABI" = "armeabi-v7a" ]; then
          echo 'set(ANDROID_ARM_NEON TRUE)'
        fi
        echo "include(\"${ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake\")"
      } > "$TOOLCHAIN_WRAPPER"
      export CMAKE_GENERATOR="Ninja"
      export CMAKE_TOOLCHAIN_FILE="$TOOLCHAIN_WRAPPER"
      export "CMAKE_TOOLCHAIN_FILE_${RUST_TARGET//-/_}=$TOOLCHAIN_WRAPPER"
      export BORING_BSSL_RUST_CPPLIB="c++_static"
      export RUSTFLAGS="-C link-arg=-lc++abi"
      export "CFLAGS_${RUST_TARGET//-/_}=-DNDEBUG"
      export "CXXFLAGS_${RUST_TARGET//-/_}=-DNDEBUG"
      cargo build --release -p concord-android --target "$RUST_TARGET"
    )
    CORE_LIB="$CONCORD_SRC/target/$RUST_TARGET/release/libconcord.so"
    cp -f "$CORE_LIB" "$CORE_OUT/libconcord.so"
    CORE_LIB="$CORE_OUT/libconcord.so"
    CORE_META='{"name":"concord","version":"0.1.1","lib":"libconcord.so"}'
  fi
fi

if [ -n "$CORE_LIB" ] && [ -z "$CORE_META" ]; then
  LEAF="$(basename "$CORE_LIB")"
  if [ "$LEAF" = "libconcord.so" ]; then
    CORE_META='{"name":"concord","version":"0.1.1","lib":"libconcord.so"}'
  elif [ "$LEAF" = "libmio_singbox.so" ]; then
    CORE_META='{"name":"sing-box","version":"1.14.11","lib":"libmio_singbox.so"}'
  fi
fi

echo "==> Building base NSH Android APK ($APP / $ABI)"
(
  cd "$APP_DIR"
  nsh package --target android --abi "$ABI"
)

BASE_NSH_APK="$APP_DIR/.nsh/out/$APP_NAME.apk"
if [ ! -f "$BASE_NSH_APK" ]; then
  echo "Base NSH APK not found at $BASE_NSH_APK" >&2
  exit 1
fi

WORK="$APP_DIR/.nsh/android-repack/$ABI"
rm -rf "$WORK"
mkdir -p "$WORK/nsh-x" "$WORK/res-src/mipmap-xxxhdpi" "$WORK/classes" "$WORK/dex"

python3 -c 'import sys,zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$BASE_NSH_APK" "$WORK/nsh-x"

NSH_SO="$WORK/nsh-x/lib/$ABI/libnsh.so"
if [ ! -f "$NSH_SO" ]; then
  echo "Missing libnsh.so for $ABI in $BASE_NSH_APK" >&2
  exit 1
fi

echo "==> Compiling Android resources & manifest"
cp -R "$ANDROID_DIR/res/"* "$WORK/res-src/"
cp -f "$APP_DIR/assets/icon.png" "$WORK/res-src/mipmap-xxxhdpi/ic_launcher.png"

python3 - "$APP_DIR/nsh.json" "$ANDROID_DIR/AndroidManifest.template.xml" "$WORK/AndroidManifest.xml" "$PACKAGE_ID" "$APP_NAME" <<'PY'
import json, sys
nsh_json, tpl_path, out_path, pkg_id, app_name = sys.argv[1:]
meta = json.load(open(nsh_json, encoding="utf-8"))
schemes = meta.get("schemes") or []
schemes_filter = ""
if schemes:
    tags = "\n".join(f'                <data android:scheme="{s}" />' for s in schemes)
    schemes_filter = (
        '            <intent-filter>\n'
        '                <action android:name="android.intent.action.VIEW" />\n'
        '                <category android:name="android.intent.category.DEFAULT" />\n'
        '                <category android:name="android.intent.category.BROWSABLE" />\n'
        f'{tags}\n'
        '            </intent-filter>'
    )
tpl = open(tpl_path, encoding="utf-8").read()
out = tpl.replace("{{PACKAGE_ID}}", pkg_id).replace("{{APP_NAME}}", app_name).replace("{{SCHEMES_FILTER}}", schemes_filter)
open(out_path, "w", encoding="utf-8").write(out)
PY

"$AAPT2" compile --dir "$WORK/res-src" -o "$WORK/res.zip"
"$AAPT2" link -o "$WORK/base.apk" -I "$ANDROID_JAR" --manifest "$WORK/AndroidManifest.xml" -R "$WORK/res.zip" \
  --min-sdk-version "$MIN_SDK" --target-sdk-version "$TARGET_SDK" \
  --version-code "$BUILD_CODE" --version-name "$APP_VERSION" --auto-add-overlay

echo "==> Compiling Java VPN bridge & Quick Settings Tile"
mapfile -t JAVA_FILES < <(find "$ANDROID_DIR/src" -name '*.java' | sort)
javac -encoding UTF-8 -source 11 -target 11 -Xlint:-options -cp "$ANDROID_JAR" -d "$WORK/classes" "${JAVA_FILES[@]}"

echo "==> Merging DEX with d8"
mapfile -t CLASS_FILES < <(find "$WORK/classes" -name '*.class' | sort)
java -cp "$D8_JAR" com.android.tools.r8.D8 --release --min-api "$MIN_SDK" --lib "$ANDROID_JAR" --output "$WORK/dex" \
  "$WORK/nsh-x/classes.dex" "${CLASS_FILES[@]}"

echo "==> Assembling APK"
cp -f "$WORK/base.apk" "$WORK/unsigned.apk"
if [ -n "$CORE_META" ]; then
  printf '%s' "$CORE_META" > "$WORK/mio-core-meta.json"
fi

python3 - "$WORK/unsigned.apk" "$WORK/dex/classes.dex" "$WORK/nsh-x/assets" "$NSH_SO" "$VPN_JNI_SO" "$ABI" "$CORE_LIB" "$WORK/mio-core-meta.json" <<'PY'
import os, sys, zipfile
apk_path, dex_path, assets_root, nsh_so, vpn_so, abi, core_lib, meta_file = sys.argv[1:]

with zipfile.ZipFile(apk_path, "r") as zin, zipfile.ZipFile(apk_path + ".tmp", "w", zipfile.ZIP_DEFLATED) as zout:
    skip = {"classes.dex", f"lib/{abi}/libnsh.so", f"lib/{abi}/libmio_vpn.so", "assets/mio-core-meta.json"}
    if core_lib:
        skip.add(f"lib/{abi}/{os.path.basename(core_lib)}")
    for item in zin.infolist():
        if item.filename in skip or item.filename.startswith("assets/"):
            continue
        zout.writestr(item, zin.read(item.filename))
    zout.write(dex_path, "classes.dex")
    if os.path.isdir(assets_root):
        for root, _, files in os.walk(assets_root):
            for f in files:
                full = os.path.join(root, f)
                rel = os.path.relpath(full, assets_root).replace("\\", "/")
                zout.write(full, f"assets/{rel}")
    zout.write(nsh_so, f"lib/{abi}/libnsh.so")
    zout.write(vpn_so, f"lib/{abi}/libmio_vpn.so")
    if core_lib and os.path.isfile(core_lib):
        zout.write(core_lib, f"lib/{abi}/{os.path.basename(core_lib)}")
    if os.path.isfile(meta_file):
        zout.write(meta_file, "assets/mio-core-meta.json")
os.replace(apk_path + ".tmp", apk_path)
PY

"$ZIPALIGN" -f -p 4 "$WORK/unsigned.apk" "$WORK/aligned.apk"

KEYSTORE="${ANDROID_KEYSTORE_PATH:-}"
KEYSTORE_PASS="${ANDROID_KEYSTORE_PASS:-android}"
KEY_ALIAS="${ANDROID_KEY_ALIAS:-androiddebugkey}"
KEY_PASS="${ANDROID_KEY_PASS:-$KEYSTORE_PASS}"

if [ -z "$KEYSTORE" ] || [ ! -f "$KEYSTORE" ]; then
  echo "WARNING: ANDROID_KEYSTORE_PATH not set; signing with ephemeral debug keystore." >&2
  KEYSTORE="$WORK/debug.keystore"
  keytool -genkeypair -keystore "$KEYSTORE" -storepass android -keypass android \
    -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=Android Debug,O=Android,C=US" >/dev/null
  KEYSTORE_PASS="android"
  KEY_ALIAS="androiddebugkey"
  KEY_PASS="android"
fi

SIGNED_APK="$OUT_DIR/${APP_NAME}-${APP_VERSION}-android-${ABI}.apk"
"$APKSIGNER" sign --ks "$KEYSTORE" --ks-pass "pass:$KEYSTORE_PASS" --ks-key-alias "$KEY_ALIAS" --key-pass "pass:$KEY_PASS" \
  --out "$SIGNED_APK" "$WORK/aligned.apk"

echo "==> Verifying signed APK"
"$APKSIGNER" verify "$SIGNED_APK"
XML_DUMP="$("$AAPT2" dump xmltree --file AndroidManifest.xml "$SIGNED_APK")"
grep -q 'extractNativeLibs([^)]*)=true' <<< "$XML_DUMP"
grep -q 'com\.mioproxy\.android\.MioVpnService' <<< "$XML_DUMP"
grep -q 'com\.mioproxy\.android\.MioVpnProvider' <<< "$XML_DUMP"
grep -q 'com\.mioproxy\.android\.MioVpnTileService' <<< "$XML_DUMP"
grep -q ':vpn' <<< "$XML_DUMP"

echo "OK: $SIGNED_APK ($(du -h "$SIGNED_APK" | cut -f1))"
