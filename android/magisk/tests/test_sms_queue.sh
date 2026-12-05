#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Runs sms_queue.sh on a computer against a temporary stand-in for the phone app's cache
# folder, with chown, chcon, stat and log replaced by fakes that only write down how they
# were called. Checks that the SMS hook's queue folders end up as the hook makes them
# (owner radio, mode 2700, the cache folder's label) and that no queued text is touched.
#
#   sh android/magisk/tests/test_sms_queue.sh
#
# Nothing outside the temporary folder is touched. Not part of the module zip.
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/../pixelcallai_uplink/sms_queue.sh
TMP=$(mktemp -d "${TMPDIR:-/tmp}/bageo-sms-queue-test.XXXXXX") || exit 2
trap 'chmod -R u+rwx "$TMP" 2>/dev/null; rm -rf "$TMP"' EXIT
export LC_ALL=C

mkdir -p "$TMP/bin"
for c in chown chcon; do
  cat > "$TMP/bin/$c" <<EOF
#!/bin/sh
echo "$c \$*" >> "$TMP/calls"
EOF
done
cat > "$TMP/bin/stat" <<EOF
#!/bin/sh
echo "stat \$*" >> "$TMP/calls"
[ -f "$TMP/label" ] && cat "$TMP/label"
exit 0
EOF
cat > "$TMP/bin/log" <<EOF
#!/bin/sh
echo "log \$*" >> "$TMP/calls"
EOF
chmod 755 "$TMP/bin/"*

fails=0
pass=0
check() {
  if eval "$2"; then
    pass=$((pass + 1))
  else
    fails=$((fails + 1))
    echo "FAIL: $1"
  fi
}
mode() { ls -ld "$1" | cut -c1-10; }
called() { grep -qxF "$1" "$TMP/calls"; }
run() {
  : > "$TMP/calls"
  PATH="$TMP/bin:$PATH" SMS_QUEUE_BASE="$BASE" sh "$SCRIPT"
}

# 1. A folder an old forwarder made as root: kept, with what is in it, and handed to radio.
BASE=$TMP/case1/cache
mkdir -p "$BASE/pixel-sms-push"
chmod 755 "$BASE/pixel-sms-push"
printf '{"v":1,"addr":"+15550001234","body":"TEST"}' > "$BASE/pixel-sms-push/0123456789abcdef0123456789abcdef.json"
echo "u:object_r:radio_data_file:s0" > "$TMP/label"
run
rc=$?
check "case1 exits 0" '[ $rc -eq 0 ]'
check "case1 push mode" '[ "$(mode "$BASE/pixel-sms-push")" = "drwx--S---" ]'
check "case1 seen made" '[ -d "$BASE/pixel-sms-seen" ] && [ ! -L "$BASE/pixel-sms-seen" ]'
check "case1 seen mode" '[ "$(mode "$BASE/pixel-sms-seen")" = "drwx--S---" ]'
check "case1 push owner" 'called "chown -h 1001:1001 $BASE/pixel-sms-push"'
check "case1 seen owner" 'called "chown -h 1001:1001 $BASE/pixel-sms-seen"'
check "case1 file owner" 'called "chown -h 1001:1001 $BASE/pixel-sms-push/0123456789abcdef0123456789abcdef.json"'
check "case1 push label" 'called "chcon -h u:object_r:radio_data_file:s0 $BASE/pixel-sms-push"'
check "case1 seen label" 'called "chcon -h u:object_r:radio_data_file:s0 $BASE/pixel-sms-seen"'
check "case1 queued text kept" '[ "$(cat "$BASE/pixel-sms-push/0123456789abcdef0123456789abcdef.json")" = "{\"v\":1,\"addr\":\"+15550001234\",\"body\":\"TEST\"}" ]'
check "case1 log line" 'called "log -t pixelcallai_uplink sms_queue.sh: folders ready: pixel-sms-push pixel-sms-seen"'

# 2. Run again: nothing changes, the text is still there.
run
check "case2 push mode" '[ "$(mode "$BASE/pixel-sms-push")" = "drwx--S---" ]'
check "case2 text kept" '[ -f "$BASE/pixel-sms-push/0123456789abcdef0123456789abcdef.json" ]'

# 3. A link in place of the folder is never followed; a plain file is replaced.
BASE=$TMP/case3/cache
mkdir -p "$BASE" "$TMP/case3/elsewhere"
echo keep > "$TMP/case3/elsewhere/file"
chmod 755 "$TMP/case3/elsewhere"
ln -s "$TMP/case3/elsewhere" "$BASE/pixel-sms-push"
echo x > "$BASE/pixel-sms-seen"
run
check "case3 push is a real folder" '[ -d "$BASE/pixel-sms-push" ] && [ ! -L "$BASE/pixel-sms-push" ]'
check "case3 link target untouched" '[ "$(mode "$TMP/case3/elsewhere")" = "drwxr-xr-x" ] && [ "$(cat "$TMP/case3/elsewhere/file")" = keep ]'
check "case3 link target not chowned" '! grep -q elsewhere "$TMP/calls"'
check "case3 seen is a folder" '[ -d "$BASE/pixel-sms-seen" ]'

# 4. The cache folder's own label is copied; without one the radio data label is used.
BASE=$TMP/case4/cache
mkdir -p "$BASE"
echo "u:object_r:radio_data_file:s0:c10,c20" > "$TMP/label"
run
check "case4 label copied" 'called "chcon -h u:object_r:radio_data_file:s0:c10,c20 $BASE/pixel-sms-push"'
rm -rf "$BASE/pixel-sms-push" "$BASE/pixel-sms-seen"
rm -f "$TMP/label"
run
check "case4 label fallback" 'called "chcon -h u:object_r:radio_data_file:s0 $BASE/pixel-sms-seen"'

# 5. No phone app cache folder: nothing is made.
BASE=$TMP/case5/cache
run
rc=$?
check "case5 exits 0" '[ $rc -eq 0 ]'
check "case5 nothing made" '[ ! -e "$TMP/case5" ]'
check "case5 no chown" '! grep -q "^chown" "$TMP/calls"'

echo "sms_queue.sh: $pass passed, $fails failed"
[ "$fails" -eq 0 ]
