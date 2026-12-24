#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Runs customize.sh on a computer with ui_print, abort, getprop and pm replaced,
# and checks the install gates: Android 9 is refused, Android 10 is accepted,
# the phone-only edition is refused on a 32-bit phone, the computer edition is not.
#
#   sh android/magisk/tests/test_install_checks.sh
#
# Nothing outside the temporary folder is touched. Not part of the module zip.
HERE=$(cd "$(dirname "$0")" && pwd)
SRC=$HERE/../pixelcallai_uplink/customize.sh
PROP=$HERE/../pixelcallai_uplink/module.prop
PKG=$HERE/../../scripts/package-uplink-module.sh
TMP=$(mktemp -d "${TMPDIR:-/tmp}/bageo-install-test.XXXXXX") || exit 2
trap 'rm -rf "$TMP"' EXIT
export LC_ALL=C

fails=0
# Where `pm path` says the app is installed; empty: not installed.
FAKE_PATH=

run_install() {
  name=$1
  api=$2
  arch=$3
  abi=$4
  sdk=$5
  mod_id=$6
  mod_name=$7
  expect=$8

  case_dir=$TMP/case-$name
  rm -rf "$case_dir"
  mkdir -p "$case_dir/system/priv-app/com.pixelcallai.streamer"
  mkdir -p "$case_dir/system/etc/permissions"
  cat > "$case_dir/module.prop" <<EOF
id=$mod_id
name=$mod_name
version=v9.9.9
versionCode=99
author=test
description=test
EOF
  dd if=/dev/zero of="$case_dir/system/priv-app/com.pixelcallai.streamer/base.apk" bs=1000 count=101 2>/dev/null
  : > "$case_dir/system/etc/permissions/privapp-permissions-com.pixelcallai.streamer.xml"
  log=$case_dir/log
  : > "$log"

  (
    API=$api
    ARCH=$arch
    FAKE_SDK=$sdk
    FAKE_ABI=$abi
    MODPATH=$case_dir
    LOG=$log
    export API ARCH FAKE_SDK FAKE_ABI MODPATH LOG
    ui_print() { printf '%s\n' "$*" >> "$LOG"; }
    abort() { printf 'ABORT %s\n' "$*" >> "$LOG"; exit 1; }
    getprop() {
      case "$1" in
        ro.build.version.sdk) printf '%s\n' "$FAKE_SDK" ;;
        ro.product.cpu.abi) printf '%s\n' "$FAKE_ABI" ;;
      esac
    }
    pm() { [ -z "$FAKE_PATH" ] || printf 'package:%s\n' "$FAKE_PATH"; }
    chcon() { return 0; }
    # customize.sh is the install script under test.
    # shellcheck disable=SC1090
    . "$SRC"
  )
  status=$?
  if [ "$expect" = ok ]; then
    if [ "$status" -ne 0 ]; then
      echo "FAIL $name: expected success, exit $status"
      cat "$log"
      fails=$((fails + 1))
      return
    fi
    if ! grep -F "Installed $mod_name v9.9.9" "$log" >/dev/null; then
      echo "FAIL $name: missing installed line"
      cat "$log"
      fails=$((fails + 1))
      return
    fi
    echo "ok $name"
    return
  fi
  if [ "$status" -eq 0 ]; then
    echo "FAIL $name: expected abort"
    cat "$log"
    fails=$((fails + 1))
    return
  fi
  if ! grep -F "$expect" "$log" >/dev/null; then
    echo "FAIL $name: abort text missing: $expect"
    cat "$log"
    fails=$((fails + 1))
    return
  fi
  if grep -F "Installed " "$log" >/dev/null; then
    echo "FAIL $name: printed success before abort"
    cat "$log"
    fails=$((fails + 1))
    return
  fi
  echo "ok $name"
}

# API 28 is Android 9. API 29 is Android 10.
run_install api28 28 arm64 "" "" pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" "older than Android 10"
run_install api29 29 arm64 "" "" pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" ok
run_install api29-phone 29 arm64 "" "" bageo_ai_call_agent "Bageo AI Call Agent" ok

# armeabi-v7a: Magisk sets ARCH=arm; if ARCH is empty, getprop names the ABI.
run_install standalone-arm 29 arm "" "" bageo_ai_call_agent "Bageo AI Call Agent" "only runs on a 64-bit phone"
run_install bridge-arm 29 arm "" "" pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" ok
run_install standalone-v7a 29 "" armeabi-v7a "" bageo_ai_call_agent "Bageo AI Call Agent" "only runs on a 64-bit phone"
run_install bridge-v7a 29 "" armeabi-v7a "" pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" ok

# $API missing: read the system property.
run_install sdk28 "" arm64 "" 28 pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" "older than Android 10"
run_install sdk29 "" arm64 "" 29 pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" ok

# An app of the same name installed by hand is refused, on the phone's own storage or on
# an adopted card; the copy an earlier version of the module installed is not.
FAKE_PATH=/data/app/~~a1==/com.pixelcallai.streamer-b2==/base.apk
run_install app-in-data 29 arm64 "" "" pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" "uninstall that app first, then install this module again"
FAKE_PATH=/mnt/expand/0000-1111/app/~~a1==/com.pixelcallai.streamer-b2==/base.apk
run_install app-on-card 29 arm64 "" "" pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" "uninstall that app first, then install this module again"
FAKE_PATH=/system/priv-app/com.pixelcallai.streamer/base.apk
run_install app-from-module 29 arm64 "" "" pixelcallai_uplink "Bageo Uplink (for Bageo on a computer)" ok
FAKE_PATH=

need() {
  if ! printf '%s\n' "$1" | grep -F -x "$2" >/dev/null; then
    echo "FAIL rewrite missing: $2"
    fails=$((fails + 1))
  fi
}

rewritten=$(bash "$PKG" --rewrite-standalone-prop "$PROP") || {
  echo "FAIL rewrite command"
  fails=$((fails + 1))
  rewritten=""
}
if [ -n "$rewritten" ]; then
  need "$rewritten" "id=bageo_ai_call_agent"
  need "$rewritten" "name=Bageo AI Call Agent"
  need "$rewritten" "updateJson=https://github.com/h4lo-void/bageo-call/releases/latest/download/bageo-phone-standalone-update.json"
  need "$rewritten" "description=Runs Bageo on this phone, with no computer. The computer edition is Bageo Uplink. Before you remove this, switch to a normal phone in the app."
  need "$rewritten" "version=v2.7.6"
  need "$rewritten" "versionCode=51"
  if ! grep -F -x "updateJson=https://github.com/h4lo-void/bageo-call/releases/latest/download/bageo-phone-module-update.json" "$PROP" >/dev/null; then
    echo "FAIL source module.prop lost the computer-edition updateJson"
    fails=$((fails + 1))
  fi
  echo "standalone module.prop rewrite:"
  printf '%s\n' "$rewritten" | grep -E '^(id|name|updateJson|description|version|versionCode)='
  echo "ok rewrite"
fi

echo "checks failed: $fails"
[ "$fails" -eq 0 ] || exit 1

# ci.yml may only add this script. The update-JSON test runs from here.
sh "$HERE/test_module_update_json.sh" || exit 1
