#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Builds fake module zips and checks write-module-update-json.sh.
#
#   sh android/magisk/tests/test_module_update_json.sh
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/../../scripts/write-module-update-json.sh
TMP=$(mktemp -d "${TMPDIR:-/tmp}/bageo-update-json-test.XXXXXX") || exit 2
trap 'rm -rf "$TMP"' EXIT
export LC_ALL=C

fails=0
fail() {
  echo "FAIL $*"
  fails=$((fails + 1))
}

python3 - "$TMP" <<'PY'
import sys, zipfile
from pathlib import Path
root = Path(sys.argv[1])
specs = {
    "bageo-phone-module-9.9.9.zip": "id=pixelcallai_uplink\nname=Bageo Uplink (for Bageo on a computer)\nversion=v9.9.9\nversionCode=91\n",
    "bageo-phone-standalone-9.9.9.zip": "id=bageo_ai_call_agent\nname=Bageo AI Call Agent\nversion=v9.9.9\nversionCode=92\n",
    "bageo-phone-standalone-bad.zip": "id=pixelcallai_uplink\nversion=v9.9.9\nversionCode=92\n",
}
for name, prop in specs.items():
    with zipfile.ZipFile(root / name, "w") as zf:
        zf.writestr("module.prop", prop)
PY

# Names the publish job's beta check looks for. These JSON names must not match.
for name in bageo-phone-module-update.json bageo-phone-standalone-update.json; do
  case $name in
    bageo-phone-module-*.zip|bageo-call-*) fail "beta check would misread $name" ;;
  esac
done

dist=$TMP/dist
mkdir -p "$dist"
cp "$TMP/bageo-phone-module-9.9.9.zip" "$TMP/bageo-phone-standalone-9.9.9.zip" "$dist/"
bash "$SCRIPT" --dist "$dist" --tag v9.9.9 || fail "both zips should write JSON"
echo "---- bageo-phone-module-update.json ----"
cat "$dist/bageo-phone-module-update.json"
echo "---- bageo-phone-standalone-update.json ----"
cat "$dist/bageo-phone-standalone-update.json"

python3 - "$dist" <<'PY' || fail "JSON contents"
import json, sys
from pathlib import Path
dist = Path(sys.argv[1])
module = json.loads((dist / "bageo-phone-module-update.json").read_text(encoding="utf-8"))
standalone = json.loads((dist / "bageo-phone-standalone-update.json").read_text(encoding="utf-8"))
assert module == {
    "version": "v9.9.9",
    "versionCode": 91,
    "zipUrl": "https://github.com/h4lo-void/bageo-call/releases/download/v9.9.9/bageo-phone-module-9.9.9.zip",
    "changelog": "https://raw.githubusercontent.com/h4lo-void/bageo-call/v9.9.9/.github/RELEASE_NOTES.md",
}, module
assert standalone["version"] == "v9.9.9"
assert standalone["versionCode"] == 92
assert standalone["zipUrl"].endswith("/bageo-phone-standalone-9.9.9.zip")
assert standalone["changelog"].endswith("/v9.9.9/.github/RELEASE_NOTES.md")
assert isinstance(module["versionCode"], int) and isinstance(standalone["versionCode"], int)
PY

beta=$TMP/beta
mkdir -p "$beta"
cp "$TMP/bageo-phone-standalone-9.9.9.zip" "$beta/"
bash "$SCRIPT" --dist "$beta" --tag v9.9.9-beta --only standalone || fail "beta should write standalone JSON"
if [ -e "$beta/bageo-phone-module-update.json" ]; then
  fail "beta wrote the computer-edition JSON"
fi
python3 - "$beta" <<'PY' || fail "beta JSON"
import json, sys
from pathlib import Path
doc = json.loads((Path(sys.argv[1]) / "bageo-phone-standalone-update.json").read_text(encoding="utf-8"))
assert doc["zipUrl"] == "https://github.com/h4lo-void/bageo-call/releases/download/v9.9.9-beta/bageo-phone-standalone-9.9.9.zip"
assert "v9.9.9-beta" in doc["changelog"]
PY

bad=$TMP/bad
mkdir -p "$bad"
cp "$TMP/bageo-phone-standalone-bad.zip" "$bad/"
if bash "$SCRIPT" --dist "$bad" --tag v9.9.9 --only standalone; then
  fail "wrong module id should be refused"
fi
if [ -e "$bad/bageo-phone-standalone-update.json" ]; then
  fail "refused run still wrote JSON"
fi

if bash "$SCRIPT" --dist "$TMP/missing" --tag v9.9.9 --only both; then
  fail "missing dist should be refused"
fi

echo "json checks failed: $fails"
[ "$fails" -eq 0 ]
