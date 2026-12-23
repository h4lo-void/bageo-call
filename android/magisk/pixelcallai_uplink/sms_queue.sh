#!/system/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Run as root by service.sh at every boot. The SMS hook runs inside the phone app
# (com.android.phone, user radio) and writes each incoming text to pixel-sms-push, with a
# pixel-sms-seen marker; the forwarder on the computer reads and deletes them as root.
# A folder made by root (an old forwarder ran `mkdir -p` there) is not writable for the
# hook and every text is lost, so both folders are put back to what the hook makes
# itself: owned by radio, mode 2700, the SELinux label of the cache folder they sit in.
# Nothing here reads, moves or deletes a queued text.
#
# radio can swap the cache folder and both queue folders for links at any moment, so no
# path through them is used for a change: the script goes into a folder, checks where it
# really is, and then only names `.` and `./<name>`. A swap after that check changes
# nothing, the script stays in the folder it checked.
BASE=${SMS_QUEUE_BASE:-/data/user_de/0/com.android.phone/cache}
OWNER=${SMS_QUEUE_OWNER:-1001:1001}
FALLBACK_LABEL=u:object_r:radio_data_file:s0

# No phone app data yet (first boot, or no telephony): nothing to fix, nothing to make.
[ -d "$BASE" ] && [ ! -L "$BASE" ] || exit 0

# Whether the folder this script is in really is $1. `env pwd`, not the shell's own pwd:
# Android's shell looks its remembered path up again instead of asking the kernel, and
# that path may lead somewhere else by then.
in_folder() { [ "$(env pwd -P 2>/dev/null)" = "$1" ]; }

# The real path of the cache folder. Its last two names (the phone app's data folder and
# cache) must be real folders; what is above them belongs to the system.
ABOVE=${BASE%/*/*}
REAL=$(cd "$ABOVE" 2>/dev/null && env pwd -P 2>/dev/null)${BASE#"$ABOVE"}
if ! cd "$BASE" 2>/dev/null || ! in_folder "$REAL"; then
  log -t pixelcallai_uplink "sms_queue.sh: the cache folder is not where it should be, skipped" 2>/dev/null || true
  exit 0
fi

label=$(stat -c %C . 2>/dev/null)
case "$label" in
  u:object_r:*) ;;
  *) label=$FALLBACK_LABEL ;;
esac

# In a subshell of its own, so the script itself stays in the cache folder.
fix_folder() (
  # A link or a plain file in its place is never followed: replaced by a folder.
  if [ -L "./$1" ] || { [ -e "./$1" ] && [ ! -d "./$1" ]; }; then
    rm -f "./$1" 2>/dev/null || exit 1
  fi
  if [ ! -d "./$1" ]; then
    mkdir "./$1" 2>/dev/null || exit 1
  fi
  cd "./$1" 2>/dev/null && in_folder "$REAL/$1" || exit 1
  chown -h "$OWNER" . 2>/dev/null
  chmod 2700 . 2>/dev/null
  chcon -h "$label" . 2>/dev/null
  # Anything left inside by root goes to radio too, so the hook can replace or prune it.
  for f in ./* ./.[!.]*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    [ -L "$f" ] && continue
    [ -f "$f" ] || continue
    chown -h "$OWNER" "$f" 2>/dev/null
    chcon -h "$label" "$f" 2>/dev/null
  done
  exit 0
)

fixed=""
for name in pixel-sms-push pixel-sms-seen; do
  fix_folder "$name" && fixed="$fixed $name"
done
log -t pixelcallai_uplink "sms_queue.sh: folders ready:${fixed:- none}" 2>/dev/null || true
exit 0
