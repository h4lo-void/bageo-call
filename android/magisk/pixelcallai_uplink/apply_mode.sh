#!/system/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Bageo: make the phone an AI answering phone ("ai") or an ordinary phone ("normal").
#
#   sh apply_mode.sh <ai|normal> <id> [ring notification voice_call music alarm system]
#
# Called as root by mode_daemon.sh (in this module folder) when the app asks for a
# switch. It runs outside the app, so it finishes even when Android stops the app on
# the way: taking the phone-app role away from Bageo can do that, which is why that
# step comes last. The numbers are the volumes to set in normal mode (worked out by
# the app; 0 = leave that one alone). A Daily Sound switch to AI (`app-nodnd-` id) gets
# them too: leaving the silent AI mode, it turns the ring and notification volumes back on.
#
#   /data/adb/pixelcallai/mode        the mode, written first; service.sh reads it at boot
#   /data/adb/pixelcallai/pending     exists until every step has worked; the app asks
#                                     for the switch again when its service starts and
#                                     finds it
#                                     (a failed switch to AI that undid all its steps
#                                     and put the phone back as a normal phone removes it)
#   /data/adb/pixelcallai/last_apply  key=value lines: id, mode, step_<name>=ok|warn|fail,
#                                     warn=volume when a normal phone's ring volume did
#                                     not come back (the switch still counts as done),
#                                     then error=<code> or result=ok, and done=1 last
#   /data/adb/pixelcallai/apply.lock  held while a run is going (its pid inside)
trap '' HUP

DIR=/data/adb/pixelcallai
PKG=com.pixelcallai.streamer
GD=com.google.android.dialer
LOG=$DIR/last_apply
LOCK=$DIR/apply.lock
# Same rule as service.sh and the app: drop every blank character and a UTF-8 BOM.
STRIP=' \t\r\n\v\f\357\273\277'

MODE=$1
ID=$2
case "$MODE" in ai|normal) ;; *) echo "usage: $0 ai|normal <id> [volumes]" >&2; exit 2 ;; esac
case "$ID" in ''|*[!A-Za-z0-9-]*) ID=invalid ;; esac
NODND=0
case "$ID" in nodnd-*|app-nodnd-*) NODND=1 ;; esac
STANDALONE_MOD=0
if [ -d "${0%/*}/system/priv-app/com.pixelcallai.streamer/bageo_assets" ] || [ -d "${0%/*}/bageo_assets" ]; then
  STANDALONE_MOD=1
fi

mkdir -p "$DIR" || exit 3
if ! mkdir "$LOCK" 2>/dev/null; then
  OLD=$(cat "$LOCK/pid" 2>/dev/null)
  # Still held only when that pid is alive and really is this script (after a reboot
  # or a SIGKILL the pid may belong to something else; service.sh also clears the
  # lock at boot).
  if [ -n "$OLD" ] && kill -0 "$OLD" 2>/dev/null && grep -qE 'apply_mode|heal_mode' "/proc/$OLD/cmdline" 2>/dev/null; then
    exit 4
  fi
  rm -rf "$LOCK"
  mkdir "$LOCK" || exit 4
fi
echo $$ > "$LOCK/pid"
trap 'rm -rf "$LOCK"' EXIT

# Stay out of any app's cgroup: Android kills the whole cgroup when it stops an app.
# Started by mode_daemon.sh this changes nothing. Best effort; ignored where not allowed.
for cg in /sys/fs/cgroup/cgroup.procs /dev/cpuctl/cgroup.procs /dev/cpuset/cgroup.procs; do
  [ -w "$cg" ] && echo $$ > "$cg" 2>/dev/null
done

if command -v timeout >/dev/null 2>&1; then T="timeout 15"; else T=""; fi
# q: run quietly with a time limit; o: same, keep stdout.
q() { $T "$@" >/dev/null 2>&1; }
o() { $T "$@" 2>/dev/null; }
note() { echo "$1" >> "$LOG"; }
IN_REVERT=0
IN_NORMAL=0
# Set before the first command of each AI step: what a failed switch to AI has to undo.
T_DIALER=0
T_GOOGLE=0
T_DND=0
T_VOL=0
OLD_ZEN=
OLD_VOL_RING=
OLD_VOL_NOTIFICATION=
PREV_MODE=$(tr -d "$STRIP" < "$DIR/mode" 2>/dev/null || echo ai)
[ "$PREV_MODE" = normal ] || PREV_MODE=ai
step() { note "step_$1=$2"; }
fail() {
  step "$1" fail
  if [ "$IN_REVERT" -eq 0 ]; then
    IN_REVERT=1
    if [ "$MODE" = normal ] && [ "$IN_NORMAL" -eq 1 ]; then
      note "revert=ai"
      echo ai > "$DIR/mode"
      apply_ai || true
      rm -f "$DIR/pending"
    elif [ "$MODE" = ai ] && [ "$PREV_MODE" = normal ]; then
      # The phone was a normal phone and the AI switch broke half way: undo every step
      # it did, so the owner's phone still rings and Google Phone answers.
      note "revert=normal"
      revert_to_normal
    else
      echo "$PREV_MODE" > "$DIR/mode"
    fi
  fi
  note "error=$2"
  note "finished=$(date +%s)"
  note "done=1"
  exit 1
}
# Retry a check for about 8 seconds (roles and settings take a moment).
until_ok() {
  n=0
  while [ "$n" -lt 20 ]; do
    "$@" && return 0
    sleep 0.4
    n=$((n + 1))
  done
  return 1
}
# Retry a check for at most $1 seconds of clock time (at least once), however long each
# try takes: for checks whose reading may be slow on some phones.
until_for() {
  end=$(( $(date +%s) + $1 ))
  shift
  while :; do
    "$@" && return 0
    [ "$(date +%s)" -lt "$end" ] || return 1
    sleep 0.4
  done
}
dialer() { o telecom get-default-dialer | tr -d "$STRIP"; }
zen() { o settings get global zen_mode | tr -d "$STRIP"; }
remove_holder() { q cmd role remove-role-holder "$1" "$2" 1 || q cmd role remove-role-holder "$1" "$2"; }
add_holder() { q cmd role add-role-holder "$1" "$2" 1 || q cmd role add-role-holder "$1" "$2"; }
# 0: PKG holds the role, 1: it does not, 2: cannot tell (command missing).
holds() {
  h=$(o cmd role get-role-holders "$1") || return 2
  case "$h" in *"$2"*) return 0 ;; *) return 1 ;; esac
}

: > "$LOG"
note "id=$ID"
note "mode=$MODE"
note "started=$(date +%s)"
echo "$MODE" > "$DIR/pending"
(: > "$DIR/.mode.test" && rm -f "$DIR/.mode.test") || fail save save_failed

# ---------------------------------------------------------------- normal phone
# A volume, set every way a phone may take it: phones differ in which of these work.
set_volume() { # stream index setting
  case "$2" in ''|*[!0-9]*) return 0 ;; esac
  [ "$2" -gt 0 ] || return 0
  q cmd media_session volume --stream "$1" --set "$2"
  q cmd audio set-volume "$1" "$2"
  [ -n "$3" ] && q settings put system "$3" "$2"
  return 0
}
# The normal phone's volumes from the script's arguments ($3 ring ... $8 system).
set_volumes() {
  set_volume 2 "$3" volume_ring
  set_volume 5 "$4" volume_notification
  set_volume 0 "$5" ""
  set_volume 3 "$6" volume_music
  set_volume 4 "$7" volume_alarm
  set_volume 1 "$8" volume_system
}
# Only the two the ringer mode mutes (ring, notification), for the second try.
set_ring_volumes() {
  set_volume 2 "$3" volume_ring
  set_volume 5 "$4" volume_notification
}
# The ringer sounds again (not silent, not vibrate only). `cmd audio set-ringer-mode` only
# exists on newer Android versions; see also ringer_by_dnd.
ringer_normal() {
  q cmd audio set-ringer-mode NORMAL
  q settings put global mode_ringer 2
}
# The ring volume as Android reports it (0 while the ringer mode or Do Not Disturb mutes
# it), read the way RING_READ names: media_session, cmd audio (newer Android) or dumpsys.
# Empty when that way prints no number.
RING_READ=
ring_level() {
  case "$RING_READ" in
    media) o cmd media_session volume --stream 2 --get | sed -n 's/.*volume is \([0-9][0-9]*\).*/\1/p' | head -n 1 ;;
    audio) o cmd audio get-stream-volume 2 | sed -n 's/.*-> *\([0-9][0-9]*\).*/\1/p' | head -n 1 ;;
    dumpsys) o dumpsys audio | sed -n '/^- STREAM_RING:/,/^- STREAM_/s/^ *streamVolume: *\([0-9][0-9]*\).*/\1/p' | head -n 1 ;;
  esac
}
# Which way this phone reports the ring volume: the first that prints a number, found
# once, so each later check runs one reading only. "none" when no way works.
pick_ring_read() {
  [ -z "$RING_READ" ] || return 0
  for RING_READ in media audio dumpsys; do
    [ -n "$(ring_level)" ] && return 0
  done
  RING_READ=none
}
# Android's own ringer mode (NORMAL, VIBRATE or SILENT); empty when it cannot be read.
ringer_mode() { o dumpsys audio | sed -n 's/^- mode (internal) = *\([A-Z]*\).*/\1/p' | head -n 1; }
# The phone rings: a ring volume above 0, then (once) the ringer mode, when the phone tells.
# With no way to read the volume, the ringer mode alone, else the mode_ringer setting.
ring_on() {
  pick_ring_read
  v=$(ring_level)
  if [ -n "$v" ]; then
    [ "$v" -gt 0 ] || return 1
  fi
  m=$(ringer_mode)
  if [ -n "$m" ]; then
    [ "$m" = NORMAL ]
    return
  fi
  [ -n "$v" ] && return 0
  [ "$(o settings get global mode_ringer | tr -d "$STRIP")" = "2" ]
}
dnd_off() { [ "$(zen)" = "0" ]; }
# Do Not Disturb going off puts back the ringer mode Android saved in zen_mode_ringer_level
# when it came on, on every Android version. With no `set-ringer-mode`, that is the way to
# a ringing phone when the ringer stayed silent (Do Not Disturb was already off, or it
# saved a silent ringer): Do Not Disturb on, the saved mode set to normal, then off again.
# False when Do Not Disturb then stays on.
ringer_by_dnd() {
  q cmd notification set_dnd on
  until_for 3 dnd_on
  q settings put global zen_mode_ringer_level 2
  q cmd notification set_dnd off
  q settings put global zen_mode 0
  until_for 6 dnd_off
}
# Bageo no longer screens calls; taking the role away again on each try.
screening_gone() {
  remove_holder android.app.role.CALL_SCREENING "$PKG"
  holds android.app.role.CALL_SCREENING "$PKG"
  [ $? -ne 0 ]
}
# Do Not Disturb stayed on: note in last_apply which mode keeps it on, so the app can
# tell the owner what to turn off in Settings > Modes. Android 15+ prints each mode of the
# current config in dumpsys as "ZenRule[id=..,state=STATE_TRUE,enabled=TRUE,..,name=..,
# zenMode=..,..pkg=..,"; older versions print them differently and only "unknown" is noted.
#   dnd_blocker=app      Bageo's own mode (left on by an older app version)
#   dnd_blocker=mode     another mode (a schedule such as Bedtime, or another app's)
#   dnd_blocker=manual   the phone's own Do Not Disturb
#   dnd_blocker=unknown  none of these could be found
#   dnd_mode=<name>      that mode's name as Settings > Modes shows it (app and mode only)
note_dnd_blocker() {
  rules=$(o dumpsys notification | sed -n '/mConfig=ZenModeConfig/,/deletedRules=/p' |
    grep 'ZenRule\[id=[^,]*,state=STATE_TRUE,enabled=TRUE' | grep -v 'OVERRIDE_DEACTIVATE')
  own=$(printf '%s\n' "$rules" | grep -F ",pkg=$PKG," | head -n 1)
  other=$(printf '%s\n' "$rules" | grep -v 'manualRule=' | grep -vF ",pkg=$PKG," | head -n 1)
  line=""
  if [ -n "$own" ]; then
    kind=app
    line=$own
  elif [ -n "$other" ]; then
    kind=mode
    line=$other
  elif printf '%s\n' "$rules" | grep -q 'manualRule='; then
    kind=manual
  else
    kind=unknown
  fi
  note "dnd_blocker=$kind"
  [ -n "$line" ] || return 0
  name=$(printf '%s\n' "$line" | sed -n 's/.*,name=\(.*\),zenMode=.*/\1/p' | head -n 1 | tr -d '\r\n')
  if [ -n "$name" ] && [ "$name" != null ]; then note "dnd_mode=$name"; fi
  return 0
}
google_ready() {
  [ "$(dialer)" = "$GD" ] || return 1
  o pm list packages -d | grep -qx "package:$GD" && return 1
  return 0
}
other_ready() {
  d=$(dialer)
  [ -n "$d" ] && [ "$d" != "$PKG" ] && [ "$d" != "null" ]
}
# Without Google Phone, the phone's own phone app among the installed packages ($1, as
# `pm list packages` prints them): the one saved before Bageo took over, else the one
# Android names as the system's, else an app that opens the dial pad: the first system app,
# or, only when the list of system apps was read and has none of them, the first one.
# Prints nothing when there is none, or when that list cannot be read (an app the owner
# installed must not go before a system app that is there): letting go of the role is then
# all that is left. heal_mode.sh picks the same way.
own_dialer() {
  for c in "$(tr -d "$STRIP" 2>/dev/null < "$DIR/orig_dialer")" "$(o telecom get-system-dialer | tr -d "$STRIP")"; do
    [ -n "$c" ] && [ "$c" != "$PKG" ] && [ "$c" != null ] || continue
    echo "$1" | grep -qxF "package:$c" || continue
    echo "$c"
    return 0
  done
  first=
  apps=
  for c in $(o cmd package query-activities --brief -a android.intent.action.DIAL -d tel: | sed -n 's#^ *\([A-Za-z0-9_.]*\)/.*#\1#p'); do
    [ "$c" != "$PKG" ] || continue
    echo "$1" | grep -qxF "package:$c" || continue
    [ -n "$first" ] || first=$c
    apps="$apps $c"
  done
  [ -n "$first" ] || return 0
  sys=$(o pm list packages -s) || return 0
  case "$sys" in *package:*) ;; *) return 0 ;; esac
  for c in $apps; do
    echo "$sys" | grep -qxF "package:$c" || continue
    echo "$c"
    return 0
  done
  echo "$first"
}
# Hand the phone app role to the phone's own phone app (no Google Phone), Bageo lets go.
give_own_dialer() {
  od=$(own_dialer "$1")
  if [ -n "$od" ]; then
    q pm enable "$od"
    add_holder android.app.role.DIALER "$od"
    q telecom set-default-dialer "$od"
  fi
  remove_holder android.app.role.DIALER "$PKG"
}
# The phone app step failed: never leave the phone without a phone app. Go back to AI
# mode (Bageo is the phone app again and answers), then report the failure.
dialer_fail() {
  IN_REVERT=1
  step dialer fail
  note "revert=ai"
  echo ai > "$DIR/mode"
  apply_ai || true
  rm -f "$DIR/pending"
  note "error=dialer_failed"
  note "finished=$(date +%s)"
  note "done=1"
  exit 1
}

# Every wait on the way to a normal phone is clock-limited: 8 + 5 + 3 + 6 + 5 + 8 + 4 = 39 s
# at most, plus about 70 commands and 5 dumpsys runs, so a run that ends as a normal phone
# stays under the 90 s the app waits for a result (SCRIPT_MAX_MS in PhoneModeManager.kt).
apply_normal() {
  IN_NORMAL=1
  # 1. Bageo no longer screens (silences) incoming calls.
  remove_holder android.app.role.CALL_SCREENING "$PKG"
  holds android.app.role.CALL_SCREENING "$PKG"
  [ $? -eq 0 ] && fail screening screening_failed
  step screening ok

  # 2. Do Not Disturb off (skipped in Daily Sound / no-DND mode unless Bageo itself
  #    turned DND on earlier). Both commands only reach the phone's own Do Not Disturb:
  #    a mode that stays on fails here.
  if [ "$NODND" -eq 1 ]; then
    if [ -f "$DIR/bageo_dnd" ]; then
      q settings put global zen_mode_ringer_level 2
      q cmd notification set_dnd off
      q settings put global zen_mode 0
      rm -f "$DIR/bageo_dnd" "$DIR/spare_mute"
    fi
    step dnd ok
    if [ "$(zen)" = "0" ] && [ "$(o settings get global mode_ringer | tr -d "$STRIP")" = "0" ]; then
      ringer_normal
    fi
    set_volumes "$@"
    step volume ok
  else
    rm -f "$DIR/bageo_dnd" "$DIR/spare_mute"
    # Going off, Do Not Disturb puts back the ringer mode saved when it came on: normal.
    q settings put global zen_mode_ringer_level 2
    q cmd notification set_dnd off
    q settings put global zen_mode 0
    until_for 8 dnd_off || { note_dnd_blocker; fail dnd dnd_failed; }
    step dnd ok

    # 3. Ringer on, volumes back (ring, notification, earpiece, media, alarm, system).
    #    Best effort: with the phone app back, no screening and Do Not Disturb off the
    #    phone is a normal phone. A ring volume that does not come back is noted
    #    (warn=volume, the app asks the owner to turn it up) and the switch goes on.
    #    Each wait is clock-limited (until_for), whatever reading this phone needs.
    ringer_normal
    set_volumes "$@"
    if ! until_for 5 ring_on; then
      ringer_by_dnd || { note_dnd_blocker; fail dnd dnd_failed; }
      ringer_normal
      set_ring_volumes "$@"
      if until_for 5 ring_on; then step volume ok; else step volume warn; note "warn=volume"; fi
    else
      step volume ok
    fi
  fi

  # 4. Undo the AI mode's root microphone mutes (controls a phone lacks are ignored).
  q cmd media.audio_flinger mute mic 0
  for c in 'Mic Mute' 'Microphone Mute' 'ADC1 Mute' 'ADC2 Mute' 'IN1 Mute' 'IN2 Mute'; do
    q tinymix "$c" 0
  done
  step mic ok

  # 5. Last, because Android may stop Bageo when it loses the role: the phone app.
  #    The new phone app takes the role over before Bageo lets go, so the phone is
  #    never without one; on any failure dialer_fail puts Bageo back.
  pkgs=$(o pm list packages)
  [ -n "$pkgs" ] || dialer_fail
  if echo "$pkgs" | grep -qx "package:$GD"; then
    ok=1
    q pm enable "$GD" || ok=0
    q pm enable "$GD/com.android.incallui.InCallServiceImpl" || ok=0
    # Only in some Google Phone versions (current ones have neither): best effort.
    q pm enable "$GD/com.android.incallui.InCallActivity"
    q pm enable "$GD/com.android.incallui.LegacyInCallActivity"
    [ "$ok" = 1 ] || dialer_fail
    o pm list packages -d | grep -qx "package:$GD" && dialer_fail
    # The DIALER role has one holder: adding Google Phone replaces Bageo.
    add_holder android.app.role.DIALER "$GD"
    q telecom set-default-dialer "$GD"
    until_for 8 google_ready || dialer_fail
  else
    # No Google Phone: the phone's own phone app takes the role (own_dialer).
    give_own_dialer "$pkgs"
    until_for 8 other_ready || dialer_fail
  fi
  step dialer ok

  # 6. Call screening once more, now that the phone app has moved: a role command of the
  #    app that was already on its way when the switch began can have put Bageo back
  #    after step 1, and Bageo must not screen a normal phone's calls.
  until_for 4 screening_gone || fail screening screening_failed
  step screening_final ok
}

# ---------------------------------------------------------------- AI phone
bageo_dialer() { [ "$(dialer)" = "$PKG" ]; }
dnd_on() { z=$(zen); [ -n "$z" ] && [ "$z" != "0" ]; }

# A failed switch to AI: put back what the steps of apply_ai changed (the phone app, the
# phone app that was turned off, Do Not Disturb, the two volumes), then the mode file.
# Google Phone goes first so the phone is never without a phone app. Best effort; the
# pending flag goes only when the phone is checked to be a normal phone again.
revert_to_normal() {
  if [ "$T_GOOGLE" -eq 1 ]; then
    q pm enable "$GD"
    q pm enable "$GD/com.android.incallui.InCallServiceImpl"
    q pm enable "$GD/com.android.incallui.InCallActivity"
    q pm enable "$GD/com.android.incallui.LegacyInCallActivity"
  fi
  if [ "$T_DND" -eq 1 ]; then
    case "$OLD_ZEN" in
      # The owner's own Do Not Disturb was on before the switch: leave it as it was.
      1|2|3) q settings put global zen_mode "$OLD_ZEN" ;;
      *) q cmd notification set_dnd off; q settings put global zen_mode 0 ;;
    esac
  fi
  if [ "$T_VOL" -eq 1 ]; then
    case "$OLD_VOL_RING" in ''|*[!0-9]*|0) ;; *) q settings put system volume_ring "$OLD_VOL_RING" ;; esac
    case "$OLD_VOL_NOTIFICATION" in ''|*[!0-9]*|0) ;; *) q settings put system volume_notification "$OLD_VOL_NOTIFICATION" ;; esac
  fi
  good=1
  if [ "$T_DIALER" -eq 1 ]; then
    remove_holder android.app.role.CALL_SCREENING "$PKG"
    if o pm list packages | grep -qx "package:$GD"; then
      add_holder android.app.role.DIALER "$GD"
      q telecom set-default-dialer "$GD"
      until_ok google_ready || good=0
    else
      give_own_dialer "$(o pm list packages)"
      until_ok other_ready || good=0
    fi
  fi
  if [ "$T_DND" -eq 1 ]; then
    case "$OLD_ZEN" in 1|2|3) ;; *) until_ok dnd_off || good=0 ;; esac
  fi
  echo normal > "$DIR/mode"
  if [ "$good" -eq 1 ]; then
    rm -f "$DIR/pending"
    note "revert_ok=1"
  else
    note "revert_ok=0"
  fi
}

apply_ai() {
  for p in RECORD_AUDIO READ_PHONE_STATE READ_PHONE_NUMBERS ANSWER_PHONE_CALLS ACCESS_NOTIFICATION_POLICY \
      POST_NOTIFICATIONS READ_CALL_LOG CALL_PHONE SEND_SMS; do
    q pm grant "$PKG" "android.permission.$p"
  done
  if [ "$STANDALONE_MOD" -eq 1 ]; then
    q pm grant "$PKG" "android.permission.READ_CONTACTS"
    q pm grant "$PKG" "android.permission.RECEIVE_SMS"
    if [ "$NODND" -eq 1 ]; then rm -f "$DIR/spare_mute"; else echo 1 > "$DIR/spare_mute"; fi
  fi
  q cmd appops set "$PKG" ACCESS_NOTIFICATION_POLICY allow
  q cmd appops set "$PKG" ANSWER_PHONE_CALLS allow
  q cmd appops set "$PKG" USE_FULL_SCREEN_INTENT allow
  q dumpsys deviceidle whitelist +"$PKG"

  # 1. Bageo is the phone app and the call screener (as service.sh does at boot).
  cur_d=$(dialer)
  if [ -n "$cur_d" ] && [ "$cur_d" != "$PKG" ] && [ "$cur_d" != "null" ]; then
    echo "$cur_d" > "$DIR/orig_dialer"
  fi
  T_DIALER=1
  q cmd role add-role-holder android.app.role.DIALER "$PKG"
  q cmd role add-role-holder android.app.role.CALL_SCREENING "$PKG"
  q telecom set-default-dialer "$PKG"
  until_ok bageo_dialer || fail dialer dialer_failed
  step dialer ok
  holds android.app.role.CALL_SCREENING "$PKG"
  [ $? -eq 1 ] && fail screening screening_failed
  step screening ok

  # 2. Only now that Bageo answers calls: Google Phone off.
  T_GOOGLE=1
  q pm disable "$GD/com.android.incallui.InCallServiceImpl"
  q pm disable "$GD/com.android.incallui.InCallActivity"
  q pm disable-user --user 0 "$GD"
  step google ok

  # 3. Do Not Disturb on, ringer and notification volume settings zero (skipped in
  #    Daily Sound / no-DND mode so notification and media audio remain normal).
  if [ "$NODND" -eq 1 ]; then
    # The phone was the silent AI phone (Bageo turned Do Not Disturb on): turn it off
    # now. Only removing the marker left Do Not Disturb on for good, because the later
    # switch to a normal phone turns it off only when the marker is there.
    if [ -f "$DIR/bageo_dnd" ]; then
      q settings put global zen_mode_ringer_level 2
      q cmd notification set_dnd off
      q settings put global zen_mode 0
      until_ok dnd_off || { note_dnd_blocker; fail dnd dnd_failed; }
      if [ "$(o settings get global mode_ringer | tr -d "$STRIP")" = "0" ]; then
        ringer_normal
      fi
      set_volume 2 "$3" volume_ring
      set_volume 5 "$4" volume_notification
      rm -f "$DIR/bageo_dnd"
    fi
    step dnd ok
    step volume ok
  else
    T_DND=1
    OLD_ZEN=$(zen)
    q settings put global zen_mode 2
    q cmd notification set_dnd on
    until_ok dnd_on || fail dnd dnd_failed
    echo 1 > "$DIR/bageo_dnd"
    step dnd ok
    T_VOL=1
    OLD_VOL_RING=$(o settings get system volume_ring | tr -d "$STRIP")
    OLD_VOL_NOTIFICATION=$(o settings get system volume_notification | tr -d "$STRIP")
    q settings put system volume_ring 0
    q settings put system volume_notification 0
    step volume ok
  fi
}

if [ "$MODE" = normal ]; then apply_normal "$@"; else apply_ai "$@"; fi
echo "$MODE" > "$DIR/mode"
if [ "$(tr -d "$STRIP" < "$DIR/mode")" = "$MODE" ]; then step save ok; else fail save save_failed; fi
rm -f "$DIR/pending"
note "result=ok"
note "finished=$(date +%s)"
note "done=1"
exit 0
