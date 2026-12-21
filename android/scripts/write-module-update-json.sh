#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Write Magisk / KernelSU update JSON next to packaged phone-module zips.
#
#   bash android/scripts/write-module-update-json.sh --dist android/magisk/dist --tag v2.7.4
#   bash android/scripts/write-module-update-json.sh --dist DIR --tag v2.7.4-beta --only standalone
#
# version and versionCode come from the zip's module.prop. The file is written
# only after those values match the JSON. A beta tag should pass --only standalone.
set -euo pipefail

DIST=""
TAG=""
ONLY="both"

usage() {
    echo "usage: $0 --dist DIR --tag TAG [--only module|standalone|both]" >&2
    exit 2
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dist) DIST=${2:-}; shift 2 ;;
        --tag) TAG=${2:-}; shift 2 ;;
        --only) ONLY=${2:-}; shift 2 ;;
        *) echo "unknown option: $1" >&2; usage ;;
    esac
done

if [ -z "$DIST" ] || [ -z "$TAG" ]; then
    usage
fi
case "$ONLY" in
    module|standalone|both) ;;
    *) echo "unknown --only: $ONLY" >&2; usage ;;
esac
if [[ ! "$TAG" =~ ^v[0-9A-Za-z._+-]+$ ]] || [[ "$TAG" == *..* ]]; then
    echo "invalid tag: $TAG" >&2
    exit 1
fi
if [ ! -d "$DIST" ]; then
    echo "dist directory not found: $DIST" >&2
    exit 1
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "python3 is required to write update JSON" >&2
    exit 1
fi
if ! command -v unzip >/dev/null 2>&1; then
    echo "unzip is required to read module.prop from the zip" >&2
    exit 1
fi

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

find_one() {
    local kind=$1
    local matches=()
    local match
    shopt -s nullglob
    matches=("$DIST"/bageo-phone-"$kind"-*.zip)
    shopt -u nullglob
    if [ "${#matches[@]}" -eq 0 ]; then
        echo "no bageo-phone-$kind zip in $DIST" >&2
        return 1
    fi
    if [ "${#matches[@]}" -ne 1 ]; then
        echo "more than one bageo-phone-$kind zip in $DIST" >&2
        return 1
    fi
    match=${matches[0]}
    case "$(basename "$match")" in
        bageo-phone-"$kind"-*.zip) ;;
        *) echo "unexpected zip name: $match" >&2; return 1 ;;
    esac
    printf '%s\n' "$match"
}

write_one() {
    local kind=$1 expect_id=$2 json_name=$3
    local zip propfile out
    zip=$(find_one "$kind") || return 1
    propfile=$WORK/module-$kind.prop
    unzip -p "$zip" module.prop > "$propfile"
    out=$DIST/$json_name
    BAGEO_PROP=$propfile \
    BAGEO_TAG=$TAG \
    BAGEO_ZIP_NAME=$(basename "$zip") \
    BAGEO_OUT=$out \
    BAGEO_EXPECT_ID=$expect_id \
    python3 - <<'PY'
import json, os, pathlib, re, sys

prop_path = pathlib.Path(os.environ["BAGEO_PROP"])
text = prop_path.read_text(encoding="utf-8")

def field(key):
    for line in text.splitlines():
        if line.startswith(key + "="):
            return line.split("=", 1)[1].strip()
    sys.exit(f"module.prop missing {key}")

version = field("version")
code_s = field("versionCode")
mod_id = field("id")
expect = os.environ["BAGEO_EXPECT_ID"]
if mod_id != expect:
    sys.exit(f"module.prop id is {mod_id}, expected {expect}")
if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", version):
    sys.exit(f"invalid module.prop version: {version}")
if not re.fullmatch(r"[1-9][0-9]*", code_s):
    sys.exit(f"invalid module.prop versionCode: {code_s}")
code = int(code_s)
tag = os.environ["BAGEO_TAG"]
zip_name = os.environ["BAGEO_ZIP_NAME"]
if "/" in zip_name or "\\" in zip_name or not zip_name.endswith(".zip"):
    sys.exit(f"invalid zip name: {zip_name}")
doc = {
    "version": version,
    "versionCode": code,
    "zipUrl": f"https://github.com/h4lo-void/bageo-call/releases/download/{tag}/{zip_name}",
    "changelog": f"https://raw.githubusercontent.com/h4lo-void/bageo-call/{tag}/.github/RELEASE_NOTES.md",
}
body = json.dumps(doc, indent=2) + "\n"
again = json.loads(body)
if again.get("version") != version or again.get("versionCode") != code:
    sys.exit("JSON version does not match the zip's module.prop")
if set(again) != {"version", "versionCode", "zipUrl", "changelog"}:
    sys.exit("JSON fields are not the Magisk update set")
out = pathlib.Path(os.environ["BAGEO_OUT"])
tmp = out.with_name(out.name + ".tmp")
tmp.write_bytes(body.encode("utf-8"))
written = json.loads(tmp.read_text(encoding="utf-8"))
if written.get("version") != version or written.get("versionCode") != code:
    if tmp.exists():
        tmp.unlink()
    sys.exit("written JSON does not match the zip's module.prop")
os.replace(tmp, out)
PY
    echo "wrote $out (version $(sed -n 's/^version=//p' "$propfile" | head -n 1), versionCode $(sed -n 's/^versionCode=//p' "$propfile" | head -n 1))"
}

want_module=0
want_standalone=0
case "$ONLY" in
    module) want_module=1 ;;
    standalone) want_standalone=1 ;;
    both) want_module=1; want_standalone=1 ;;
esac

if [ "$want_module" -eq 1 ]; then
    write_one module pixelcallai_uplink bageo-phone-module-update.json
fi
if [ "$want_standalone" -eq 1 ]; then
    write_one standalone bageo_ai_call_agent bageo-phone-standalone-update.json
fi
