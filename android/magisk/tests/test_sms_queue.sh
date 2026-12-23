#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Runs sms_queue.sh on a computer against a temporary stand-in for the phone app's cache
# folder, with chown, chcon, stat and log replaced by fakes that only write down how they
# were called, and chmod, mkdir, rm and pwd by ones that do that and then the real thing.
# Checks that the SMS hook's queue folders end up as the hook makes them (owner radio, mode
# 2700, the cache folder's label), that no queued text is touched, and that a folder
# swapped for a link half way never leads the script to files elsewhere.
#
#   sh android/magisk/tests/test_sms_queue.sh
#
# Nothing outside the temporary folder is touched. Not part of the module zip.
HERE=$(cd "$(dirname "$0")" && pwd)
SCRIPT=$HERE/../pixelcallai_uplink/sms_queue.sh
TMP=$(mktemp -d "${TMPDIR:-/tmp}/bageo-sms-queue-test.XXXXXX") || exit 2
trap 'chmod -R u+rwx "$TMP" 2>/dev/null; rm -rf "$TMP"' EXIT
export LC_ALL=C
TMP=$(cd "$TMP" && /bin/pwd -P)

# Every fake command is a step. With $TMP/swap (lines: which step, `stay` or `back`, the
# folder, where the link leads) the folder is moved aside and a link put in its place just
# before that step; `back` undoes it before the next one, `gone` deletes the folder instead
# of moving it (pwd then fails for a script that is in it). Files are written down by where
# they really are, whatever path the script used.
cat > "$TMP/fake.sh" <<'FAKE'
T=$1; name=$2; shift 2
step=$(( $(cat "$T/step" 2>/dev/null || echo 0) + 1 ))
echo "$step" > "$T/step"
if [ -f "$T/swap" ]; then
  { read -r at; read -r how; read -r what; read -r to; } < "$T/swap"
  if [ "$step" -eq "$at" ]; then
    if [ "$how" = gone ]; then /bin/rm -rf "$what"; elif [ -e "$what" ]; then mv "$what" "$what.real"; fi
    ln -s "$to" "$what"
    echo "$name" > "$T/swapped"
  elif [ "$how" = back ] && [ "$step" -eq $((at + 1)) ] && [ -L "$what" ]; then
    /bin/rm -f "$what"
    if [ -e "$what.real" ]; then mv "$what.real" "$what"; fi
  fi
fi
# A link itself for chown -h, chcon -h and rm; what it leads to for chmod.
place() {
  if [ -d "$1" ] && { [ ! -L "$1" ] || [ "$name" = chmod ]; }; then
    (cd -P "$1" && /bin/pwd -P)
  else
    echo "$(cd -P "$(dirname "$1")" && /bin/pwd -P)/$(basename "$1")"
  fi
}
# $T/no_pwd: what is wrong with pwd on this phone (fails, or prints nothing). Files belong
# to root unless their name starts with "radio-"; $T/no_stat: stat fails for files.
case "$name" in
  pwd)
    if [ -f "$T/no_pwd" ]; then [ "$(cat "$T/no_pwd")" = empty ]; exit; fi
    exec /bin/pwd "$@" ;;
  log) echo "log $*" >> "$T/calls"; exit 0 ;;
  stat)
    if [ "$2" = '%u %h' ]; then
      [ ! -f "$T/no_stat" ] || exit 1
      case "$3" in */radio-*) uid=1001 ;; *) uid=0 ;; esac
      set -- $(ls -ldn "$3")
      echo "$uid $2"
      exit 0
    fi
    echo "stat $*" >> "$T/calls"; [ -f "$T/label" ] && cat "$T/label"; exit 0 ;;
esac
opts=
while [ $# -gt 1 ]; do opts="$opts $1"; shift; done
echo "$name$opts $(place "$1")" >> "$T/calls"
case "$name" in chown|chcon) exit 0 ;; esac
exec "/bin/$name" $opts "$1"
FAKE
mkdir -p "$TMP/bin"
for c in chown chcon chmod mkdir rm pwd stat log; do
  printf '#!/bin/sh\nexec sh "%s" "%s" %s "$@"\n' "$TMP/fake.sh" "$TMP" "$c" > "$TMP/bin/$c"
done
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
  rm -f "$TMP/step"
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

# 6. The cache folder or a queue folder is swapped for a link to a folder elsewhere while
# the script runs: before each of its steps in turn, for good or only for that one step.
# Nothing elsewhere may be handed over, relabelled, made or removed, and the queued text
# stays.
echo "u:object_r:radio_data_file:s0" > "$TMP/label"
swap_run() { # step, stay|back|gone, folder ("" is the cache folder itself)
  rm -rf "$TMP/case6" "$TMP/swapped"
  BASE=$TMP/case6/cache
  for d in "$BASE" "$TMP/case6/elsewhere"; do
    mkdir -p "$d/pixel-sms-push" "$d/pixel-sms-seen"
    echo keep > "$d/file"
    echo keep > "$d/pixel-sms-push/file"
    echo keep > "$d/pixel-sms-seen/file"
    chmod 755 "$d" "$d/pixel-sms-push" "$d/pixel-sms-seen"
  done
  printf '%s\n%s\n%s\n%s\n' "$1" "$2" "$BASE${3:+/$3}" "$TMP/case6/elsewhere" > "$TMP/swap"
  before=$(ls -lR "$TMP/case6/elsewhere")
  run
  rc=$?
  rm -f "$TMP/swap"
}
for folder in "" pixel-sms-push pixel-sms-seen; do
  for how in stay back gone; do
    n=1
    swap_run "$n" "$how" "$folder"
    while [ -f "$TMP/swapped" ] && [ "$n" -lt 100 ]; do
      at="case6 ${folder:-cache} swapped ($how) before step $n, $(cat "$TMP/swapped")"
      check "$at: exits 0" '[ $rc -eq 0 ]'
      check "$at: $(grep -m 1 elsewhere "$TMP/calls")" '! grep -q elsewhere "$TMP/calls"'
      check "$at: elsewhere as it was" '[ "$(ls -lR "$TMP/case6/elsewhere")" = "$before" ]'
      [ "$how" = gone ] || check "$at: queued text kept" '[ "$(find "$TMP/case6" -name file | wc -l | tr -d " ")" = 6 ]'
      n=$((n + 1))
      swap_run "$n" "$how" "$folder"
    done
    check "case6 ${folder:-cache} ($how): every step tried" '[ "$n" -gt 10 ] && [ "$n" -lt 100 ]'
  done
done
# And without a swap the same folders are all handed over.
check "case6 no swap: folder and text owner" 'called "chown -h 1001:1001 $BASE/pixel-sms-push" && called "chown -h 1001:1001 $BASE/pixel-sms-push/file"'
check "case6 no swap: folder and text label" 'called "chcon -h u:object_r:radio_data_file:s0 $BASE/pixel-sms-seen" && called "chcon -h u:object_r:radio_data_file:s0 $BASE/pixel-sms-seen/file"'

# 7. A phone where `env pwd -P` does not work (no env, pwd fails, pwd prints nothing): the
# folders are set up all the same, a root-made one and a missing one, and the log says so.
for broken in env fail empty; do
  BASE=$TMP/case7-$broken/cache
  mkdir -p "$BASE/pixel-sms-push"
  chmod 755 "$BASE/pixel-sms-push"
  echo TEST > "$BASE/pixel-sms-push/text"
  if [ "$broken" = env ]; then
    printf '#!/bin/sh\nexit 127\n' > "$TMP/bin/env"
    chmod 755 "$TMP/bin/env"
  else
    echo "$broken" > "$TMP/no_pwd"
  fi
  run
  rc=$?
  rm -f "$TMP/bin/env" "$TMP/no_pwd"
  check "case7 $broken: exits 0" '[ $rc -eq 0 ]'
  check "case7 $broken: push mode" '[ "$(mode "$BASE/pixel-sms-push")" = "drwx--S---" ]'
  check "case7 $broken: seen made" '[ "$(mode "$BASE/pixel-sms-seen")" = "drwx--S---" ]'
  check "case7 $broken: owners" 'called "chown -h 1001:1001 $BASE/pixel-sms-push" && called "chown -h 1001:1001 $BASE/pixel-sms-seen"'
  check "case7 $broken: labels" 'called "chcon -h u:object_r:radio_data_file:s0 $BASE/pixel-sms-push" && called "chcon -h u:object_r:radio_data_file:s0 $BASE/pixel-sms-seen"'
  check "case7 $broken: text handed over" 'called "chown -h 1001:1001 $BASE/pixel-sms-push/text"'
  check "case7 $broken: said so" 'called "log -t pixelcallai_uplink sms_queue.sh: pwd does not work here, folders set up the old way, unchecked"'
  check "case7 $broken: folders ready" 'called "log -t pixelcallai_uplink sms_queue.sh: folders ready: pixel-sms-push pixel-sms-seen"'
done

# 8. pwd works and says the cache folder is somewhere else (the folder above it is a link):
# nothing is touched.
BASE=$TMP/case8/app/cache
mkdir -p "$TMP/case8/elsewhere/cache/pixel-sms-push"
chmod 755 "$TMP/case8/elsewhere/cache/pixel-sms-push"
ln -s "$TMP/case8/elsewhere" "$TMP/case8/app"
run
rc=$?
check "case8 exits 0" '[ $rc -eq 0 ]'
check "case8 nothing handed over" '! grep -Eq "^(chown|chmod|chcon|mkdir|rm) " "$TMP/calls"'
check "case8 folder as it was" '[ "$(mode "$TMP/case8/elsewhere/cache/pixel-sms-push")" = "drwxr-xr-x" ]'
check "case8 said so" 'called "log -t pixelcallai_uplink sms_queue.sh: the cache folder is not where it should be, skipped"'

# 9. Of the files in a queue folder only root's own go to radio: not a second name of a
# file elsewhere, not a file that is radio's already. Where stat cannot tell, all do.
BASE=$TMP/case9/cache
Q=$BASE/pixel-sms-push
mkdir -p "$Q"
echo keep > "$TMP/case9/other"
ln "$TMP/case9/other" "$Q/linked"
echo TEST > "$Q/radio-text"
echo TEST > "$Q/root-text"
echo TEST > "$Q/.root-hidden"
run
check "case9 hard link left alone" '! grep -q "/linked$" "$TMP/calls"'
check "case9 radio's file left alone" '! grep -q "/radio-text$" "$TMP/calls"'
for f in root-text .root-hidden; do
  check "case9 $f owner" 'called "chown -h 1001:1001 $Q/$f"'
  check "case9 $f label" 'called "chcon -h u:object_r:radio_data_file:s0 $Q/$f"'
done
: > "$TMP/no_stat"
run
rm -f "$TMP/no_stat"
check "case9 no stat: root's file owner" 'called "chown -h 1001:1001 $Q/root-text"'
check "case9 no stat: root's file label" 'called "chcon -h u:object_r:radio_data_file:s0 $Q/root-text"'

echo "sms_queue.sh: $pass passed, $fails failed"
[ "$fails" -eq 0 ]
