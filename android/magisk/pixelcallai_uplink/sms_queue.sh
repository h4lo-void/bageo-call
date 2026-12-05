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
BASE=${SMS_QUEUE_BASE:-/data/user_de/0/com.android.phone/cache}
OWNER=${SMS_QUEUE_OWNER:-1001:1001}
FALLBACK_LABEL=u:object_r:radio_data_file:s0

# No phone app data yet (first boot, or no telephony): nothing to fix, nothing to make.
[ -d "$BASE" ] && [ ! -L "$BASE" ] || exit 0

label=$(stat -c %C "$BASE" 2>/dev/null)
case "$label" in
  u:object_r:*) ;;
  *) label=$FALLBACK_LABEL ;;
esac

fixed=""
for name in pixel-sms-push pixel-sms-seen; do
  d="$BASE/$name"
  # A link or a plain file in its place is never followed: replaced by a folder.
  if [ -L "$d" ] || { [ -e "$d" ] && [ ! -d "$d" ]; }; then
    rm -f "$d" 2>/dev/null || continue
  fi
  if [ ! -d "$d" ]; then
    mkdir "$d" 2>/dev/null || continue
  fi
  chown -h "$OWNER" "$d" 2>/dev/null
  chmod 2700 "$d" 2>/dev/null
  chcon -h "$label" "$d" 2>/dev/null
  # Anything left inside by root goes to radio too, so the hook can replace or prune it.
  for f in "$d"/* "$d"/.[!.]*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    [ -L "$f" ] && continue
    [ -f "$f" ] || continue
    chown -h "$OWNER" "$f" 2>/dev/null
    chcon -h "$label" "$f" 2>/dev/null
  done
  fixed="$fixed $name"
done
log -t pixelcallai_uplink "sms_queue.sh: folders ready:${fixed:- none}" 2>/dev/null || true
exit 0
