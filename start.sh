#!/usr/bin/env sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Bageo - start the agent on macOS / Linux.
#
#   ./start.sh            (macOS: or double-click start.command)
#   ./start.sh --install-service   (Linux: run in the background, and at login)
#
# On macOS in a downloaded release (agent and "Bageo Status.app" next to this
# script) it opens Bageo Status and ends. Bageo then runs in the background,
# with an icon in the menu bar. Bageo Status reads .env, offers the adb download
# and opens the web console the first time. Use --console to run Bageo in this
# terminal instead. --install-service and --remove-service are for Linux;
# on macOS they only explain that, and do not start Bageo.
#
# On Linux, ./start.sh runs in this terminal (Ctrl+C stops it).
# --install-service writes a systemd user service, starts it, and starts it
# again at login. --remove-service stops that service and deletes it.
# If that service is already running, ./start.sh does not start a second copy.
#
# With --console or --build, on Linux, or when Bageo Status is not there, in order:
#   1. reads settings from .env next to this script (optional, see .env.example)
#   2. finds the agent program (a downloaded release, or builds it with Rust)
#   3. makes sure adb (Android platform-tools) is there, offering to download it
#      (on Linux, if adb says "no permissions", it prints how to fix that)
#   4. starts the agent and opens the web console
#   5. the first time the agent answers, puts a "Bageo Console" shortcut to the
#      web console on the desktop (macOS: .webloc; Linux: an app menu entry,
#      copied to the desktop folder when there is one; the icon is bageo.png
#      when that file is next to this script)
#
# Options: --console           run Bageo in this terminal, not in the background
#          --no-browser        do not open the web console
#          --yes               answer "yes" to the platform-tools download
#          --build             build from source even when a program is already there
#          --no-shortcut       no desktop shortcut (or BAGEO_NO_SHORTCUT=1)
#          --install-service   Linux: run in the background, and at login
#          --remove-service    Linux: stop that background service and remove it
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cd "$root"

console=0; no_browser=0; yes=0; build=0; no_shortcut=0
install_service=0; remove_service=0
for arg in "$@"; do
  case "$arg" in
    --console) console=1 ;;
    --no-browser) no_browser=1 ;;
    --yes) yes=1 ;;
    --build) build=1 ;;
    --no-shortcut) no_shortcut=1 ;;
    --install-service) install_service=1 ;;
    --remove-service) remove_service=1 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

say() { printf '[bageo] %s\n' "$*"; }

load_env() {
  if [ ! -f .env ]; then return 0; fi
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in ''|'#'*) continue ;; esac
    case "$line" in *=*) ;; *) continue ;; esac
    key=$(printf '%s' "${line%%=*}" | tr -d ' \t')
    val=${line#*=}
    val=$(printf '%s' "$val" | sed -e 's/^[ \t]*//' -e 's/[ \t\r]*$//' -e 's/^"\(.*\)"$/\1/' -e "s/^'\(.*\)'\$/\1/")
    case "$key" in ''|*[!A-Za-z0-9_]*) continue ;; esac
    if eval "[ -z \"\${$key+x}\" ]"; then export "$key=$val"; fi
  done < .env
}

# Linux background service. Always exits. macOS only explains Bageo Status.
linux_service() {
  if [ "$(uname -s)" = Darwin ]; then
    say "On macOS, use Bageo Status. It runs Bageo in the background."
    say "--install-service and --remove-service are for Linux."
    exit 0
  fi
  if ! command -v systemctl >/dev/null 2>&1; then
    if [ "$remove_service" -eq 1 ]; then
      say "systemd was not found, so there is no background service to remove."
      exit 0
    fi
    say "systemd was not found, so this cannot install a background service."
    say "That is normal in some WSL setups, in containers, and on computers that do not use systemd."
    say "Run ./start.sh in this terminal instead. Closing it stops Bageo."
    exit 1
  fi
  load_env
  unit_dir="$HOME/.config/systemd/user"
  unit="$unit_dir/bageo.service"
  if [ "$remove_service" -eq 1 ]; then
    systemctl --user stop bageo || true
    systemctl --user disable bageo || true
    rm -f "$unit"
    systemctl --user daemon-reload || true
    say "The Bageo background service is removed."
    exit 0
  fi
  mkdir -p "$unit_dir"
  # A quoted path keeps spaces; "%" is doubled so systemd does not read it as
  # a specifier. start.sh changes to its own folder itself.
  unit_root=$(printf '%s' "$root" | sed 's/%/%%/g')
  cat > "$unit" <<EOF
[Unit]
Description=Bageo

[Service]
Type=simple
Environment=BAGEO_SERVICE=1
ExecStart="$unit_root/start.sh" --console --no-browser --no-shortcut
Restart=on-failure

[Install]
WantedBy=default.target
EOF
  if ! systemctl --user daemon-reload; then
    say "systemd did not accept the service. This computer may not be running systemd."
    exit 1
  fi
  if ! systemctl --user enable --now bageo; then
    say "systemd could not start the Bageo service."
    exit 1
  fi
  svc_port=${AGENT_PORT:-8787}
  say "Bageo is running in the background."
  say "web console: http://localhost:$svc_port/"
  say "logs: journalctl --user -u bageo"
  say "To start at boot even when you are not logged in, run: loginctl enable-linger"
  exit 0
}

if [ "$install_service" -eq 1 ] && [ "$remove_service" -eq 1 ]; then
  echo "use only one of --install-service and --remove-service" >&2
  exit 2
fi
if [ "$install_service" -eq 1 ] || [ "$remove_service" -eq 1 ]; then
  linux_service
fi

# A downloaded release on macOS: hand over to Bageo Status, which runs Bageo in the background.
if [ "$console" -eq 0 ] && [ "$build" -eq 0 ] && [ "$(uname -s)" = Darwin ] \
  && [ -x "$root/agent" ] && [ -d "$root/Bageo Status.app" ]; then
  say "Bageo runs in the background. Its icon is in the menu bar (--console: run it in this terminal)."
  # macOS may run a downloaded app from a temporary copy: say where Bageo is.
  open "$root/Bageo Status.app" --env "BAGEO_AGENT=$root/agent"
  exit 0
fi

# 1. .env -> environment (real environment variables win)
load_env
case "$(printf '%s' "${BAGEO_NO_SHORTCUT:-}" | tr '[:upper:]' '[:lower:]')" in
  1|true|yes|on) no_shortcut=1 ;;
esac

port=${AGENT_PORT:-8787}
url="http://localhost:$port/"

# The service's own start.sh sets BAGEO_SERVICE=1 (INVOCATION_ID is not used:
# some desktops pass it on to every terminal). A second ./start.sh must not
# bind the same port.
if [ "$(uname -s)" = Linux ] && command -v systemctl >/dev/null 2>&1 \
  && [ "${BAGEO_SERVICE:-}" != 1 ]; then
  svc_state=$(systemctl --user is-active bageo 2>/dev/null || true)
  svc_state=$(printf '%s' "$svc_state" | tr -d '[:space:]')
  if [ "$svc_state" = active ] || [ "$svc_state" = activating ]; then
    say "Bageo is already running in the background."
    say "web console: $url"
    say "logs: journalctl --user -u bageo -f   (stop it: systemctl --user stop bageo)"
    if [ "$no_browser" -eq 0 ]; then
      if command -v open >/dev/null 2>&1; then open "$url" || true
      elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$url" >/dev/null 2>&1 || true
      fi
    fi
    exit 0
  fi
fi

# 2. the agent program
agent=""
if [ "$build" -eq 0 ]; then
  for c in "$root/agent" "$root/bin/agent" "$root/target/release/agent"; do
    if [ -x "$c" ]; then agent=$c; break; fi
  done
fi
if [ -z "$agent" ]; then
  if command -v cargo >/dev/null 2>&1; then
    say "building the agent (first time takes a few minutes)..."
    cargo build --release -p agent
    agent="$root/target/release/agent"
  else
    say "The agent program was not found."
    say "Either download a release from the project's GitHub Releases page and unpack it here,"
    say "or install Rust (https://rustup.rs) and run this script again to build it."
    exit 1
  fi
fi

# 3. adb (only needed for phones on USB)
usb=$(printf '%s' "${USB_BRIDGE:-on}" | tr '[:upper:]' '[:lower:]')
case "$usb" in 0|false|off|no) usb_off=1 ;; *) usb_off=0 ;; esac
if [ "$usb_off" -eq 0 ] && [ -z "${ADB_BIN:-}" ]; then
  if [ ! -x "$root/platform-tools/adb" ] && ! command -v adb >/dev/null 2>&1; then
    say "adb (Android platform-tools) was not found. It is needed to reach a phone over USB."
    # A fixed platform-tools release, checked against its SHA-256 before it is unpacked.
    pt_version=37.0.3
    case "$(uname -s)" in
      Darwin) pt=darwin; pt_sha256=df21339b9371fef9b19264404338dc686f59a88a1dce634b963da344909001d6 ;;
      Linux) pt=linux; pt_sha256=214548146cadb2ca3508143d8a1d4be4c59de5bb837253e3ede89ed74cf450d1 ;;
      *) pt=""; pt_sha256="" ;;
    esac
    # Google's Linux platform-tools is x86-64 only.
    if [ "$pt" = linux ]; then
      case "$(uname -m)" in x86_64|amd64) ;; *) pt=""; pt_sha256="" ;; esac
    fi
    answer=y
    if [ "$yes" -eq 0 ] && [ -t 0 ]; then
      printf 'Download it from Google (about 7 MB) into ./platform-tools? [Y/n] '
      read -r answer || answer=n
    fi
    case "$answer" in
      ''|y|Y|yes|Yes)
        if [ -z "$pt" ]; then
          say "no platform-tools download for this system; install adb with your package manager (for example: sudo apt install adb)."
        elif ! command -v unzip >/dev/null 2>&1; then
          say "unzip is not installed; install adb with your package manager instead (brew install android-platform-tools / apt install adb)."
        else
          tmp=$(mktemp -d)
          pt_url="https://dl.google.com/android/repository/platform-tools_r$pt_version-$pt.zip"
          say "downloading platform-tools $pt_version..."
          if command -v curl >/dev/null 2>&1; then
            curl -fsSL -o "$tmp/pt.zip" "$pt_url"
          else
            wget -q -O "$tmp/pt.zip" "$pt_url"
          fi
          if command -v sha256sum >/dev/null 2>&1; then
            got=$(sha256sum "$tmp/pt.zip" | awk '{print $1}')
          else
            got=$(shasum -a 256 "$tmp/pt.zip" | awk '{print $1}')
          fi
          if [ "$got" != "$pt_sha256" ]; then
            rm -rf "$tmp"
            say "the platform-tools download does not match its expected checksum; nothing was installed."
            say "install adb with your package manager instead (brew install android-platform-tools / apt install adb)."
            exit 1
          fi
          unzip -q -o "$tmp/pt.zip" -d "$root"
          rm -rf "$tmp"
          [ -x "$root/platform-tools/adb" ] || { say "the download did not contain adb"; exit 1; }
          say "adb installed at $root/platform-tools/adb"
        fi
        ;;
      *) say "continuing without adb: phones on USB will not connect until it is installed." ;;
    esac
  fi
fi

# Print only. Do not change udev rules or group membership.
if [ "$(uname -s)" = Linux ] && [ "$usb_off" -eq 0 ]; then
  adb_bin=""
  if [ -n "${ADB_BIN:-}" ] && [ -x "${ADB_BIN}" ]; then
    adb_bin=$ADB_BIN
  elif [ -x "$root/platform-tools/adb" ]; then
    adb_bin=$root/platform-tools/adb
  elif command -v adb >/dev/null 2>&1; then
    adb_bin=$(command -v adb)
  fi
  if [ -n "$adb_bin" ]; then
    if command -v timeout >/dev/null 2>&1; then
      adb_out=$(timeout 8 "$adb_bin" devices 2>&1 || true)
    else
      adb_out=$("$adb_bin" devices 2>&1 || true)
    fi
    case "$adb_out" in
      *"no permissions"*)
        say "adb says no permissions: add a udev rule and join the plugdev group, then log in again (Debian/Ubuntu: sudo apt install android-sdk-platform-tools-common and sudo usermod -aG plugdev \$USER; Fedora/Arch: install android-udev or add a udev rule, and join plugdev or adbusers)."
        ;;
    esac
  fi
fi

# 4. run
say "starting $agent"
say "web console: $url   (Ctrl+C here stops the agent)"
if [ "$no_browser" -eq 0 ]; then
  (
    sleep 2
    if command -v open >/dev/null 2>&1; then open "$url"
    elif command -v xdg-open >/dev/null 2>&1; then xdg-open "$url" >/dev/null 2>&1
    fi
  ) &
fi

# 5. desktop shortcut to the web console, once the agent answers; kept when it exists
shortcut_label() {
  loc=""
  if [ "$(uname -s)" = Darwin ]; then loc=$(defaults read -g AppleLocale 2>/dev/null || true); fi
  [ -n "$loc" ] || loc=${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}
  case "$loc" in
    zh*) echo "Bageo 控制台" ;;
    ja*) echo "Bageo コンソール" ;;
    ko*) echo "Bageo 콘솔" ;;
    es*) echo "Consola de Bageo" ;;
    fr*) echo "Console Bageo" ;;
    de*) echo "Bageo-Konsole" ;;
    pt*) echo "Console do Bageo" ;;
    *) echo "Bageo Console" ;;
  esac
}
make_shortcut() {
  label=$(shortcut_label)
  if [ "$(uname -s)" = Darwin ]; then
    file="$HOME/Desktop/$label.webloc"
    if [ ! -d "$HOME/Desktop" ] || [ -e "$file" ]; then return 0; fi
    cat > "$file" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>URL</key>
  <string>$url</string>
</dict>
</plist>
EOF
    return 0
  fi
  apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
  file="$apps/bageo-console.desktop"
  if [ -e "$file" ]; then return 0; fi
  mkdir -p "$apps"
  icon=web-browser
  if [ -f "$root/bageo.png" ]; then icon=$root/bageo.png; fi
  cat > "$file" <<EOF
[Desktop Entry]
Type=Application
Name=$label
Comment=$url
Exec=xdg-open $url
Icon=$icon
Terminal=false
Categories=Network;
EOF
  chmod +x "$file"
  desk=$(xdg-user-dir DESKTOP 2>/dev/null || true)
  [ -n "$desk" ] || desk="$HOME/Desktop"
  if [ -d "$desk" ] && [ "$desk" != "$HOME" ] && [ ! -e "$desk/bageo-console.desktop" ]; then
    cp "$file" "$desk/bageo-console.desktop"
    chmod +x "$desk/bageo-console.desktop"
    # GNOME only starts desktop files marked as trusted.
    gio set "$desk/bageo-console.desktop" metadata::trusted true >/dev/null 2>&1 || true
  fi
}
if [ "$no_shortcut" -eq 0 ]; then
  # Ask the agent where it listens: 127.0.0.1 unless AGENT_HOST names one address.
  case "${AGENT_HOST:-}" in
    ''|0.0.0.0|::) probe_host=127.0.0.1 ;;
    *:*) probe_host="[${AGENT_HOST}]" ;;
    *) probe_host=$AGENT_HOST ;;
  esac
  (
    i=0
    while [ "$i" -lt 60 ]; do
      sleep 2
      i=$((i + 1))
      if command -v curl >/dev/null 2>&1; then
        curl -fsS -o /dev/null --max-time 2 "http://$probe_host:$port/health" 2>/dev/null || continue
      elif command -v wget >/dev/null 2>&1; then
        wget -q -O /dev/null -T 2 "http://$probe_host:$port/health" 2>/dev/null || continue
      fi
      make_shortcut || true
      break
    done
  ) &
fi
exec "$agent"
