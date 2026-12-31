# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

"""Forward SMS received by Android phones to your Bageo notification channels.

Optional add-on. For every phone that `adb devices` reports, except one running the
phone-only edition (standalone), two sources are read:

  * hook queue (optional, needs root): the Bageo app's LSPosed hook drops one
    JSON file per incoming SMS into QUEUE_DIR on the phone, even while the phone is
    still locked after a reboot. Checked every SMS_PUSH_SEC; a file is deleted only
    after its message was delivered.
  * inbox: rows of content://sms/inbox past a saved (_id, date) cursor, read with
    `adb shell content query` every SMS_INBOX_SEC. Skipped while the agent has a call
    in progress.

A message seen by both sources is sent once. One message is the same phone, sender
(the whole number), text (every character) and sent time (the service centre's stamp in
the message); a side without a sent time is never matched. Two messages from one source
are two texts, even with the same words. A phone that stays locked after a restart
keeps its texts from the messages app until the first unlock, for days if nobody
unlocks it; the hook forwards them as they arrive, and when the phone is unlocked
Android writes them to the inbox with that day's date and new row ids. Those rows are
recognised the same way for SENT_KEEP_SEC and skipped.
What is already on a phone when it is first seen is never forwarded: its queued files
are discarded and the inbox cursor starts at the newest row.

Delivery: POST {AGENT_URL}/calls/api/notify/send, which hands the message to every
notification channel configured in the agent's web console. A message that could not
be delivered stays where it is and is tried again.

adb: one binary is used throughout and `adb kill-server` is never called, because
restarting the adb server drops the agent's USB link to the phones.

The log never contains message texts or complete phone numbers.

  sms_forward.py             run until stopped
  sms_forward.py --once      one cycle
  sms_forward.py --dry-run   one cycle; nothing is sent, deleted or saved

Standard library only. Settings: environment variables, or KEY=VALUE lines in
<SMS_HOME>/sms_forward.env (see sms_forward.env.example and README.md).
"""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Callable


def default_home(user_home: Path) -> tuple[Path, bool]:
    """The state folder when SMS_HOME is not set: ~/.bageo-call/sms. Installs from
    before the rename to Bageo used ~/.myna-call/sms; while only that one exists it
    stays in use, so state, log and settings carry over. Returns (folder, is_old)."""
    new = user_home / ".bageo-call" / "sms"
    old = user_home / ".myna-call" / "sms"
    if not new.exists() and old.is_dir():
        return old, True
    return new, False


if os.environ.get("SMS_HOME"):
    HOME, HOME_IS_OLD = Path(os.environ["SMS_HOME"]).expanduser(), False
else:
    HOME, HOME_IS_OLD = default_home(Path.home().expanduser())


def _load_env(path: Path) -> None:
    """KEY=VALUE lines; variables already set in the environment win."""
    try:
        text = path.read_text(encoding="utf-8-sig")
    except OSError:
        return
    for line in text.splitlines():
        line = line.strip()
        if line and not line.startswith("#") and "=" in line:
            key, val = line.split("=", 1)
            os.environ.setdefault(key.strip(), val.strip().strip("\"'"))


_load_env(Path(os.environ.get("SMS_ENV_FILE") or HOME / "sms_forward.env").expanduser())


def _pairs(spec: str) -> dict[str, str]:
    """'a=1,b=2' -> {'A': '1', 'B': '2'}"""
    out = {}
    for part in re.split(r"[,;]", spec):
        key, _, val = part.partition("=")
        if key.strip() and val.strip():
            out[key.strip().upper()] = val.strip()
    return out


def _env_num(name: str, default: float, low: float, high: float) -> float:
    try:
        val = float(os.environ.get(name, "").strip() or default)
    except ValueError:
        return default
    return min(max(val, low), high) if val == val else default  # NaN is not a setting


def _env_flag(name: str, default: bool) -> bool:
    val = os.environ.get(name, "").strip().lower()
    if not val:
        return default
    return val not in ("0", "false", "no", "off")


STATE = HOME / "state.json"
HEALTH = HOME / "health.json"
LOCK = HOME / "sms_forward.lock"
LOG = HOME / "sms_forward.log"
LOG_MAX = 2 * 1024 * 1024

def _default_local_agent_dirs() -> list[Path]:
    out: list[Path] = []
    if os.environ.get("BAGEO_DIR", "").strip():
        out.append(Path(os.environ["BAGEO_DIR"].strip()).expanduser())
    here = Path(__file__).resolve()
    if len(here.parents) > 2:
        out.append(here.parents[2])
    if os.environ.get("LOCALAPPDATA", "").strip():
        out.append(Path(os.environ["LOCALAPPDATA"].strip()) / "Programs" / "Bageo")
    out.append(Path.home().expanduser() / "Library" / "Application Support" / "Bageo")
    out.append(Path.cwd())
    return out


LOCAL_AGENT_DIRS: list[Path] = _default_local_agent_dirs()


def local_agent_token(dirs: list[Path] | None = None) -> str:
    """The console password of a Bageo running on this computer (ui_password in
    settings.json, else CALLS_UI_TOKEN in .env), when AGENT_URL is local."""
    host = (urllib.parse.urlsplit(AGENT_URL).hostname or "").lower()
    if host not in ("127.0.0.1", "localhost", "::1"):
        return ""
    for root in (LOCAL_AGENT_DIRS if dirs is None else dirs):
        cfg = read_json(Path(root) / "data" / "calls" / "config" / "settings.json")
        pw = cfg.get("ui_password")
        if isinstance(pw, str) and pw.strip():
            return pw.strip()
        try:
            env_text = (Path(root) / ".env").read_text(encoding="utf-8-sig")
        except OSError:
            continue
        for line in env_text.splitlines():
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                k, v = line.split("=", 1)
                if k.strip() == "CALLS_UI_TOKEN":
                    tok = v.strip().strip("\"'")
                    if tok:
                        return tok
    return ""


AGENT_URL = (os.environ.get("AGENT_URL", "").strip() or "http://127.0.0.1:8787").rstrip("/")
AGENT_TOKEN = os.environ.get("AGENT_TOKEN", "").strip()
SMS_LANG = os.environ.get("SMS_LANG", "").strip()
# Empty = every phone adb reports, except one running the phone-only edition.
SERIALS = [s.strip() for s in os.environ.get("SMS_SERIALS", "").split(",") if s.strip()]
# ICCID=label for SIM cards that do not report their own number. Keyed by the card, so
# the label follows it into another phone.
SIM_NUMBERS = _pairs(os.environ.get("SMS_SIM_NUMBERS", ""))
# Off = never run `su` on the phone: no hook queue, inbox through the plain shell only.
USE_SU = _env_flag("SMS_USE_SU", True)
PUSH_SEC = _env_num("SMS_PUSH_SEC", 4, 1, 3600)
INBOX_SEC = _env_num("SMS_INBOX_SEC", 60, 5, 86400)
# Messages forwarded are remembered with their sent time this long. Phones next to the
# computer can stay locked after a restart for weeks; Android hands the texts of that time
# to the messages app only at the first unlock.
SENT_KEEP_SEC = 60 * 86400
SENT_MAX = 5000  # remembered messages, all phones together
SENT_PER_KEY = 20  # messages kept for one phone + sender + text
# The sent time is the service centre's stamp in the message itself (whole seconds). The hook
# and the messages app (date_sent) read it from the same first part with the same Android
# call, so one text gives the same value to the millisecond. A hook from before this release
# took the stamp of the last part; the parts of one text are stamped as they reach the
# service centre, one right after the other, so 2 s is the most two readings of one text
# differ.
SENT_MATCH_MS = 2000
# An inbox row written this long after its sent time was held back, by the phone (locked
# since a restart) or by the network (phone off or out of reach: the carrier keeps texts
# for days). Only the log says so: such a row is matched like any other (to a hook file with
# the same sent time, never to another row), because a text held back by the network, or by
# a phone without the hook, was never forwarded, and a phone clock that runs ahead makes any
# row look late.
HELD_SEC = 12 * 3600
# Sent times before this are a phone that did not know its clock, not a time.
SENT_MIN_MS = 946684800000  # 2000-01-01
# More new inbox rows than this at once means the cursor is stale; they are skipped.
FLOOD_CAP = int(_env_num("SMS_FLOOD_CAP", 20, 1, 10000))

DEVICES_SEC = 30
ADB_REFRESH_SEC = 300
SIM_SEC = 6 * 3600
SIM_RETRY_SEC = 600
QUEUE_RETRY_MAX_SEC = 300
IN_CALL_RECHECK_SEC = 15
BEAT_SEC = 1800
LATE_SEC = 300  # add the receive time when a message is forwarded later than this
SEND_GAP_SEC = 1.5
SENDS_PER_TICK = 15
INBOX_ROW_TRIES = 5  # inbox polls in a row a message may fail to read before it is skipped
BODY_MAX = 3000  # the agent cuts a whole notification at 3500 characters
# The text goes to the agent whole: it tells copies apart by the whole text and cuts it
# only for showing. This is more than the longest text a phone takes (255 parts of 153).
SMS_TEXT_MAX = 40000
LANG_REFRESH_SEC = 60  # the agent's language (and time zone) are asked again this often
LANG_RETRY_SEC = 30
LANG_TRIES = 2  # quick tries in a row before waiting LANG_RETRY_SEC
LANG_WAIT_SEC = 180  # messages wait this long for the agent's language, then go out in English
HEALTH_TIMEOUT = 4.0
SEND_TIMEOUT = 30.0

QUEUE_DIR = "/data/user_de/0/com.android.phone/cache/pixel-sms-push"
QUEUE_NAME = re.compile(r"[0-9a-f]{16,64}\.json")
# What the hook found when the phone app started (written by SmsRilHook, no text or number in
# it), with the phone's clock and uptime so a file left from an earlier boot is not believed.
HOOK_FILE = "/data/user_de/0/com.android.phone/cache/pixel-sms-hook.json"
HOOK_READ = (f"cat {HOOK_FILE} 2>/dev/null; echo; "
             "echo @@BOOT $(date +%s) $(cut -d. -f1 /proc/uptime); echo @@END")
HOOK_SEC = 60  # how often each phone's hook status is read
HOOK_REPORT_SEC = 300  # an unchanged status is sent to the agent again this often
HOOK_WORD = re.compile(r"[a-z][a-z0-9_]{0,31}")
LIST_QUEUE = (f"[ -d {QUEUE_DIR} ] || {{ echo @@NODIR; exit 0; }}; cd {QUEUE_DIR}; "
              "for f in *.json; do [ -e $f ] || continue; echo @@FILE $f $(stat -c %Y $f); cat $f; echo; done; "
              "echo @@END")
# The phone-only edition registers these; the computer edition's manifest does not
# (android/app/src/standalone/AndroidManifest.xml). No root needed to see them.
STANDALONE_PKG = "com.pixelcallai.streamer"
STANDALONE_MARKERS = ("BageoModeTileService", f"{STANDALONE_PKG}.bageo-modes")
PKG_PROBE = f"dumpsys package {STANDALONE_PKG}; echo @@PKG $?"
# Magisk module ids. A directory with neither `disable` nor `remove` is the enabled one.
# `su` rejects a script that contains a single quote.
MODULE_STANDALONE = "bageo_ai_call_agent"
MODULE_UPLINK = "pixelcallai_uplink"
MODULE_PROBE = (
    "for m in bageo_ai_call_agent pixelcallai_uplink; do "
    "d=/data/adb/modules/$m; "
    "if [ -d $d ]; then echo @@MOD $m dir; "
    "[ -e $d/disable ] && echo @@MOD $m disable; "
    "[ -e $d/remove ] && echo @@MOD $m remove; "
    "else echo @@MOD $m absent; fi; done; echo @@END"
)
# Retail name first, same order as DeviceName.kt. Never the user-editable device name.
MODEL_PROPS = (
    "ro.product.marketname",
    "ro.product.vendor.marketname",
    "ro.product.odm.marketname",
    "ro.config.marketing_name",
    "ro.product.model",
)
MODEL_QUERY = "; ".join(
    f'printf "%s\\n" "@@PROP {prop} $(getprop {prop})"' for prop in MODEL_PROPS)
# The inbox is read in two steps: which messages are new (numbers only, so the text of a
# message can never pass for another row), then each of them on its own.
INBOX_IDS_QUERY = "content query --uri content://sms/inbox --projection _id:date --where {where} --sort _id"
INBOX_ONE_QUERY = ("content query --uri content://sms/inbox --projection _id:address:date:date_sent:sub_id:body "
                   "--where {where}")
INBOX_MAX_QUERY = "content query --uri content://sms/inbox --projection _id:date"
SIM_QUERY = ("content query --uri content://telephony/siminfo "
             "--projection _id:sim_id:icc_id:number:carrier_name")
INBOX_ID_ROW = re.compile(r"Row: \d+ _id=(\d+), date=(\d+)")
# A message that was deleted between the two steps.
GONE = "gone"
SIM_ROW = re.compile(r"^Row: \d+ _id=(\d+), sim_id=(-?\d+), icc_id=(.*?), number=(.*?), carrier_name=(.*)$", re.M)

# Labels of the forwarded message. The SMS text itself is never translated; its label says it is the sender's own words.
TEXTS: dict[str, dict[str, str]] = {
    "en": {
        "title": "New SMS", "sep": ": ", "from": "From", "to": "To", "text": "Original SMS",
        "received": "Received", "late": "forwarded late", "device": "Device",
        "unknown": "(unknown)", "truncated": "(truncated)", "flood_title": "SMS forwarder",
        "flood": "{device}: {count} messages that were never forwarded appeared in the inbox "
                 "at once. They were skipped; a backlog is not forwarded.",
        "skipped": "{device}: a message received {received} could not be read from the inbox, "
                   "so it was not forwarded. Check it on the phone.",
    },
    "zh-TW": {
        "title": "新簡訊", "sep": "：", "from": "寄件人", "to": "收件號碼", "text": "簡訊原文",
        "received": "收到時間", "late": "延遲轉發", "device": "裝置",
        "unknown": "（不明）", "truncated": "（已截斷）", "flood_title": "簡訊轉發",
        "flood": "{device}：收件匣一次出現 {count} 則尚未轉發的簡訊，已略過，不會補發。",
        "skipped": "{device}：{received} 收到的一則簡訊讀不出來，沒有轉發，請到手機上看。",
    },
    "zh-CN": {
        "title": "新短信", "sep": "：", "from": "发件人", "to": "接收号码", "text": "短信原文",
        "received": "接收时间", "late": "延迟转发", "device": "设备",
        "unknown": "（未知）", "truncated": "（已截断）", "flood_title": "短信转发",
        "flood": "{device}：收件箱一次出现 {count} 条尚未转发的短信，已跳过，不会补发。",
        "skipped": "{device}：{received} 收到的一条短信读不出来，没有转发，请到手机上查看。",
    },
    "ja": {
        "title": "新着SMS", "sep": "：", "from": "差出人", "to": "宛先", "text": "SMS原文",
        "received": "受信日時", "late": "遅れて転送", "device": "端末",
        "unknown": "（不明）", "truncated": "（省略）", "flood_title": "SMS転送",
        "flood": "{device}：未転送のSMSが受信トレイに一度に{count}件見つかりました。"
                 "これらは転送せずにスキップしました。",
        "skipped": "{device}：{received} に受信したSMSを読み取れなかったため、転送していません。"
                   "スマホで確認してください。",
    },
    "ko": {
        "title": "새 문자", "sep": ": ", "from": "보낸 사람", "to": "받은 번호", "text": "문자 원문",
        "received": "수신 시각", "late": "지연 전달", "device": "기기",
        "unknown": "(알 수 없음)", "truncated": "(잘림)", "flood_title": "문자 전달",
        "flood": "{device}: 받은편지함에 전달되지 않은 문자 {count}건이 한꺼번에 나타났습니다. "
                 "건너뛰었으며 나중에 전달하지 않습니다.",
        "skipped": "{device}: {received}에 받은 문자를 읽지 못해 전달하지 않았습니다. 휴대폰에서 확인하세요.",
    },
    "es": {
        "title": "Nuevo SMS", "sep": ": ", "from": "De", "to": "Para", "text": "SMS original",
        "received": "Recibido", "late": "reenviado con retraso", "device": "Dispositivo",
        "unknown": "(desconocido)", "truncated": "(truncado)", "flood_title": "Reenvío de SMS",
        "flood": "{device}: aparecieron a la vez {count} mensajes sin reenviar en la bandeja de "
                 "entrada. Se omitieron; los mensajes atrasados no se reenvían.",
        "skipped": "{device}: no se pudo leer un mensaje recibido el {received}, así que no se "
                   "reenvió. Revísalo en el teléfono.",
    },
    "fr": {
        "title": "Nouveau SMS", "sep": " : ", "from": "De", "to": "À", "text": "SMS d'origine",
        "received": "Reçu", "late": "transféré en retard", "device": "Appareil",
        "unknown": "(inconnu)", "truncated": "(tronqué)", "flood_title": "Transfert de SMS",
        "flood": "{device} : {count} messages non transférés sont apparus d'un coup dans la boîte "
                 "de réception. Ils ont été ignorés ; les anciens messages ne sont pas transférés.",
        "skipped": "{device} : un message reçu le {received} n'a pas pu être lu, il n'a donc pas "
                   "été transféré. Vérifiez-le sur le téléphone.",
    },
    "de": {
        "title": "Neue SMS", "sep": ": ", "from": "Von", "to": "An", "text": "Original-SMS",
        "received": "Empfangen", "late": "verspätet weitergeleitet", "device": "Gerät",
        "unknown": "(unbekannt)", "truncated": "(gekürzt)", "flood_title": "SMS-Weiterleitung",
        "flood": "{device}: {count} nicht weitergeleitete Nachrichten sind auf einmal im "
                 "Posteingang erschienen. Sie wurden übersprungen; ältere Nachrichten werden "
                 "nicht nachträglich weitergeleitet.",
        "skipped": "{device}: Eine am {received} empfangene Nachricht konnte nicht gelesen werden "
                   "und wurde nicht weitergeleitet. Bitte auf dem Telefon nachsehen.",
    },
    "pt": {
        "title": "Novo SMS", "sep": ": ", "from": "De", "to": "Para", "text": "SMS original",
        "received": "Recebido", "late": "encaminhado com atraso", "device": "Dispositivo",
        "unknown": "(desconhecido)", "truncated": "(truncado)", "flood_title": "Encaminhamento de SMS",
        "flood": "{device}: {count} mensagens não encaminhadas apareceram de uma só vez na caixa "
                 "de entrada. Foram ignoradas; mensagens antigas não são encaminhadas.",
        "skipped": "{device}: não foi possível ler uma mensagem recebida em {received}, então ela "
                   "não foi encaminhada. Confira no telefone.",
    },
}


def log(msg: str) -> None:
    line = time.strftime("%Y-%m-%d %H:%M:%S ") + msg
    try:
        LOG.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        if LOG.exists() and LOG.stat().st_size > LOG_MAX:
            LOG.replace(LOG.with_name(LOG.name + ".1"))
        with LOG.open("a", encoding="utf-8") as f:
            f.write(line + "\n")
    except Exception:
        pass
    try:
        print(line, flush=True)
    except Exception:
        pass


def iso(ts: float) -> str:
    """Local time with its UTC offset."""
    return dt.datetime.fromtimestamp(ts).astimezone().isoformat(timespec="seconds")


def err_tag(e: BaseException) -> str:
    """An exception for the log: its type and line, not its message (which may quote data)."""
    tb = e.__traceback__
    while tb is not None and tb.tb_next is not None:
        tb = tb.tb_next
    return f"{type(e).__name__} at line {tb.tb_lineno}" if tb else type(e).__name__


def read_json(path: Path) -> dict:
    try:
        obj = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    return obj if isinstance(obj, dict) else {}


def write_json(path: Path, obj: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps(obj, ensure_ascii=False, indent=1), encoding="utf-8")
    os.replace(tmp, path)


# --- language --------------------------------------------------------------------------

def normalize_lang(code: str) -> str:
    """A language code as the agent reads it; anything unknown is English."""
    t = (code or "").strip().lower().replace("_", "-")
    if t in ("zh-tw", "zh-hant", "zh-hk", "zh"):
        return "zh-TW"
    if t in ("zh-cn", "zh-hans", "zh-sg"):
        return "zh-CN"
    base = t.split("-")[0]
    return base if base in TEXTS else "en"


class Language:
    """Language of the message labels: SMS_LANG, else the language the agent's
    notifications are in, else English.

    Until the agent has told its language once, code() answers None: messages wait
    (they stay queued or unread and are tried again) for up to LANG_WAIT_SEC, and only
    then go out in English. The agent is asked again every LANG_REFRESH_SEC, so a change
    in the web console reaches the labels within a minute.
    """

    def __init__(self, explicit: str = "", fetch: Callable[[], str | None] | None = None) -> None:
        self.fixed = normalize_lang(explicit) if explicit.strip() else ""
        self.fetch = fetch
        self.value: str | None = None
        self.next_check = 0.0
        self.waiting_since: float | None = None

    def ask(self) -> str | None:
        for _ in range(LANG_TRIES):
            try:
                got = self.fetch() if self.fetch else None
            except Exception:
                got = None
            if got:
                return got
        return None

    def code(self) -> str | None:
        if self.fixed:
            return self.fixed
        if not self.fetch:
            return "en"
        now = time.time()
        if now >= self.next_check:
            got = self.ask()
            if got:
                self.value = normalize_lang(got)
                self.next_check = now + LANG_REFRESH_SEC
            else:  # agent not answering: keep what we have and ask again soon
                self.next_check = now + LANG_RETRY_SEC
        if self.value:
            return self.value
        if self.waiting_since is None:
            self.waiting_since = now
        return "en" if now - self.waiting_since >= LANG_WAIT_SEC else None


class AgentZone:
    """The agent's UTC offset, for the receive time of late messages; asked at most every
    LANG_REFRESH_SEC. None (this machine's own zone) until the agent has told it."""

    def __init__(self, fetch: Callable[[], dt.tzinfo | None] | None = None) -> None:
        self.fetch = fetch
        self.value: dt.tzinfo | None = None
        self.next_check = 0.0

    def get(self) -> dt.tzinfo | None:
        now = time.time()
        if self.fetch and now >= self.next_check:
            try:
                got = self.fetch()
            except Exception:
                got = None
            if got is not None:
                self.value = got
                self.next_check = now + LANG_REFRESH_SEC
            else:
                self.next_check = now + LANG_RETRY_SEC
        return self.value


# --- agent -----------------------------------------------------------------------------

def agent_request(path: str, payload: dict | None = None, timeout: float = 10.0) -> tuple[int, object]:
    """(HTTP status, parsed JSON or None). Status 0 = no answer."""
    headers = {"Accept": "application/json"}
    data = None
    if payload is not None:
        data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        headers["Content-Type"] = "application/json; charset=utf-8"
    tok = AGENT_TOKEN or local_agent_token()
    if tok:
        headers["Authorization"] = f"Bearer {tok}"
    req = urllib.request.Request(AGENT_URL + path, data=data, headers=headers,
                                 method="GET" if data is None else "POST")
    host = (urllib.parse.urlsplit(AGENT_URL).hostname or "").lower()
    if host in ("127.0.0.1", "localhost", "::1"):
        # An agent on this machine is never reached through a system proxy.
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    else:
        opener = urllib.request.build_opener()
    try:
        with opener.open(req, timeout=timeout) as r:
            status, raw = r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, None
    except Exception:
        return 0, None
    try:
        return status, json.loads(raw.decode("utf-8"))
    except ValueError:
        return status, None


# deliver(): the agent took the message as a copy of one it already has ("skipped": "duplicate").
VIA_AGENT_COPY = "agent:200 (a copy it already has)"
# A forwarded record's "copy" for such a message: handled, but it stands for no other message.
COPY_AT_AGENT = "agent"


def deliver(title: str, body: str, sender: str = "", text: str = "", to: str = "", serial: str = "",
            device: str = "", received_ms: int = 0, ref: str = "", sub_id: int | None = None,
            sent_ms: int = 0) -> tuple[bool, str]:
    """Hand a message to the agent's notification channels. (delivered, reason).

    With a sender or text the request also says it is an SMS and carries its parts:
    sender, text, the receiving line, the phone, the time it arrived and `ref` (the
    agent stores a message with the same `ref` only once), and when known the sender's
    time `sent_ms` (the agent takes the same sender, text and sent time only once). The
    agent keeps it for the console's SMS page and the desktop status app. An older agent
    ignores the extra fields."""
    payload = {"title": title, "body": body}
    if sender or text:
        payload.update({"kind": "sms", "from": sender, "text": text[:SMS_TEXT_MAX], "to": to, "serial": serial,
                        "device": device, "received_ms": int(received_ms or 0), "ref": ref})
        if sub_id is not None:
            payload["sub_id"] = int(sub_id)  # the SIM it came in on: a reply goes out on it
        if sent_ms and sent_ms >= SENT_MIN_MS:
            payload["sent_ms"] = int(sent_ms)
    status, obj = agent_request("/calls/api/notify/send", payload, SEND_TIMEOUT)
    if status == 401:
        fresh = local_agent_token()
        if fresh and fresh != AGENT_TOKEN:
            globals()["AGENT_TOKEN"] = fresh
            status, obj = agent_request("/calls/api/notify/send", payload, SEND_TIMEOUT)
    if status == 200 and isinstance(obj, dict) and obj.get("ok") is True:
        if obj.get("skipped") == "duplicate":
            return True, VIA_AGENT_COPY
        return True, "agent:200"
    if status == 200:
        return False, "agent: no notification channel accepted it (set one up in the web console)"
    if status == 401:
        if AGENT_TOKEN:
            return False, ("agent:401 (the agent does not accept AGENT_TOKEN: it must be the same as the "
                           "console password, CALLS_UI_TOKEN)")
        return False, ("agent:401 (the console has a password but AGENT_TOKEN is not set: "
                       "set AGENT_TOKEN to that password, or no SMS are forwarded)")
    if status == 0:
        return False, "agent: no answer (is it running? check AGENT_URL)"
    return False, f"agent:{status}"


def agent_health() -> dict | None:
    status, obj = agent_request("/health", timeout=HEALTH_TIMEOUT)
    return obj if status == 200 and isinstance(obj, dict) else None


def agent_in_call() -> bool:
    """A call is in progress. False when the agent does not answer."""
    health = agent_health()
    try:
        return int((health or {}).get("active_call_count") or 0) > 0
    except (TypeError, ValueError):
        return False


def agent_language() -> str | None:
    """The language of the agent's notifications: its notify_language, or on an agent
    that does not report one, the language it speaks."""
    health = agent_health() or {}
    for key in ("notify_language", "language"):
        lang = health.get(key)
        if isinstance(lang, str) and lang.strip():
            return lang
    return None


def agent_utc_offset() -> dt.tzinfo | None:
    """The agent's time zone as a fixed UTC offset, from the local_time in its /health
    (e.g. 2026-11-13T07:52:22+08:00); None when it does not say."""
    stamp = (agent_health() or {}).get("local_time")
    if not isinstance(stamp, str) or not stamp.strip():
        return None
    try:
        parsed = dt.datetime.fromisoformat(stamp.strip().replace("Z", "+00:00"))
    except ValueError:
        return None
    return parsed.tzinfo if parsed.utcoffset() is not None else None


def agent_adb_path() -> str:
    """The adb binary an agent on this machine uses, when it reports a full path."""
    usb = (agent_health() or {}).get("usb_bridge")
    path = usb.get("adb_path") if isinstance(usb, dict) else ""
    return path if isinstance(path, str) and os.path.isabs(path) and os.path.isfile(path) else ""


# --- adb -------------------------------------------------------------------------------

def adb_candidates() -> list[str]:
    """Places adb usually lives, in the order they are tried after ADB_BIN."""
    exe = "adb.exe" if os.name == "nt" else "adb"
    out: list[str] = []
    on_path = shutil.which("adb")
    if on_path:
        out.append(on_path)
    sdks = [os.environ.get("ANDROID_HOME", ""), os.environ.get("ANDROID_SDK_ROOT", "")]
    if os.environ.get("LOCALAPPDATA"):
        sdks.append(os.path.join(os.environ["LOCALAPPDATA"], "Android", "Sdk"))
    home = Path.home()
    sdks += [str(home / "Library" / "Android" / "sdk"), str(home / "Android" / "Sdk")]
    out += [os.path.join(sdk, "platform-tools", exe) for sdk in sdks if sdk]
    here = Path(__file__).resolve()
    roots = ([here.parents[2]] if len(here.parents) > 2 else []) + [Path.cwd()]
    out += [str(root / "platform-tools" / exe) for root in roots]
    return out


def find_adb(agent_hint: str = "") -> str:
    """ADB_BIN if set (and nothing else), else the agent's adb, else the usual places."""
    explicit = os.path.expanduser(os.environ.get("ADB_BIN", "").strip().strip("\"'"))
    if explicit:
        return explicit if os.path.isfile(explicit) else (shutil.which(explicit) or "")
    if agent_hint and os.path.isfile(agent_hint):
        return agent_hint
    return next((p for p in adb_candidates() if os.path.isfile(p)), "")


def _run(cmd: list[str], timeout: float) -> tuple[int, str, str]:
    # No console window per call on Windows.
    extra = {"creationflags": 0x08000000} if os.name == "nt" else {}
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=timeout, stdin=subprocess.DEVNULL, **extra)
    except Exception as e:
        return 1, "", type(e).__name__
    out = (p.stdout or b"").decode("utf-8", "replace").replace("\r\n", "\n")
    err = (p.stderr or b"").decode("utf-8", "replace").replace("\r\n", "\n")
    return p.returncode, out, err


class Adb:
    """Runs one adb binary. Never calls `adb kill-server`."""

    def __init__(self, hint: Callable[[], str] | None = None) -> None:
        self.path = ""
        self.hint = hint

    def refresh(self) -> None:
        hint = ""
        if self.hint and not os.environ.get("ADB_BIN", "").strip():
            try:
                hint = self.hint()
            except Exception:
                hint = ""
        if not hint and self.path and os.path.isfile(self.path):
            return  # keep the binary in use: switching between adb versions restarts the server
        chosen = find_adb(hint)
        if chosen != self.path:
            log(f"adb binary={chosen or '(not found)'}")
            self.path = chosen

    def __call__(self, args: list[str], timeout: float = 20) -> tuple[int, str, str]:
        if not self.path:
            return 1, "", "no adb"
        return _run([self.path, *args], timeout)


def su(adb, serial: str, script: str, timeout: float = 20) -> tuple[int, str, str]:
    assert "'" not in script
    return adb(["-s", serial, "shell", f"su -c '{script}'"], timeout)


def parse_devices(out: str) -> dict[str, str] | None:
    """`adb devices` output -> {serial: state}; None when it is not a device list."""
    lines = out.splitlines()
    start = next((i for i, line in enumerate(lines) if line.startswith("List of devices")), None)
    if start is None:
        return None
    found = {}
    for line in lines[start + 1:]:
        parts = line.split()
        if len(parts) >= 2 and not parts[0].startswith("*"):
            found[parts[0]] = parts[1]
    return found


def adb_devices(adb) -> dict[str, str] | None:
    code, out, _ = adb(["devices"], 15)
    return parse_devices(out) if code == 0 else None


def select_ready(present: dict[str, str], serials: list[str]) -> list[str]:
    """Phones to read: state `device`, and listed in SMS_SERIALS when that is set."""
    ready = [s for s, state in present.items() if state == "device"]
    return [s for s in serials if s in ready] if serials else ready


def printable_prop(value: str) -> str:
    """A trimmed property value, or '' when it is blank or not printable."""
    value = value.strip()
    if not value or any(ord(ch) < 32 or ord(ch) == 127 for ch in value):
        return ""
    return value


def phone_model(adb, serial: str) -> str:
    """Retail name when the phone publishes one (Redmi K60 Ultra, not 23078PND5G).

    Same order as DeviceName.kt. One shell for every property. Never reads the
    user-editable Bluetooth or device name, which can be a person's name.
    """
    code, out, _ = adb(["-s", serial, "shell", MODEL_QUERY], 10)
    if code != 0 and "@@PROP" not in out:
        return ""
    found: dict[str, str] = {}
    for line in out.splitlines():
        m = re.match(r"@@PROP (\S+)(?: (.*))?$", line.rstrip("\r"))
        if m:
            found[m.group(1)] = m.group(2) or ""
    for key in MODEL_PROPS:
        name = printable_prop(found.get(key, ""))
        if name:
            return name
    return ""


def package_has_standalone(out: str) -> bool | None:
    """Whether a package dump shows a phone-only component. None if the dump was cut off."""
    if "@@PKG" not in out:
        return None
    return any(marker in out for marker in STANDALONE_MARKERS)


def parse_modules(out: str) -> dict[str, str] | None:
    """module id -> enabled, disabled or absent. None if the listing did not finish."""
    lines = [line.strip() for line in out.splitlines()]
    if "@@END" not in lines:
        return None
    flags: dict[str, set[str]] = {}
    for line in lines:
        m = re.fullmatch(r"@@MOD (\S+) (dir|absent|disable|remove)", line)
        if m:
            flags.setdefault(m.group(1), set()).add(m.group(2))
    found = {}
    for name in (MODULE_STANDALONE, MODULE_UPLINK):
        got = flags.get(name, set())
        if "dir" not in got:
            found[name] = "absent"
        elif "disable" in got or "remove" in got:
            found[name] = "disabled"
        else:
            found[name] = "enabled"
    return found


def edition_is_standalone(package_hit: bool | None, modules: dict[str, str] | None) -> bool | None:
    """True when this phone runs the phone-only edition. None when it could not be told.

    The installed app is the authority: a standalone-only component means that edition.
    An enabled `pixelcallai_uplink` module means the phone was switched to the computer
    edition, even if a leftover `bageo_ai_call_agent` directory is still there, and even
    if the package dump still names a standalone component. When the dump cannot be read,
    an enabled standalone module (and no enabled uplink) is enough: do not take its queue.
    """
    uplink = (modules or {}).get(MODULE_UPLINK)
    standalone_mod = (modules or {}).get(MODULE_STANDALONE)
    if uplink == "enabled":
        return False
    if package_hit is True:
        return True
    if package_hit is False:
        return False
    if standalone_mod == "enabled":
        return True
    if modules is not None:
        return False
    return None


def detect_standalone(adb, serial: str) -> bool | None:
    """One package dump, and one `su` module check when SMS_USE_SU is on."""
    code, out, _ = adb(["-s", serial, "shell", PKG_PROBE], 15)
    package_hit = package_has_standalone(out) if code == 0 or "@@PKG" in out else None
    modules = None
    if USE_SU:
        _, mod_out, _ = su(adb, serial, MODULE_PROBE, 15)
        modules = parse_modules(mod_out)
    return edition_is_standalone(package_hit, modules)


def ce_unlocked(adb, serial: str) -> bool:
    """The phone was unlocked since boot, so its SMS database is readable."""
    code, out, _ = adb(["-s", serial, "shell", "getprop sys.user.0.ce_available"], 10)
    return code == 0 and out.strip() == "true"


# --- device data -----------------------------------------------------------------------

def parse_queue(out: str) -> list[tuple[str, int, dict | None]] | None:
    """[(file, mtime, json or None)] oldest first; None if the listing did not finish."""
    lines = [line.strip() for line in out.split("\n")]
    if "@@NODIR" in lines:
        return []
    if "@@END" not in lines:
        return None
    items = []
    for i, line in enumerate(lines):
        m = re.fullmatch(r"@@FILE (\S+) (\d+)", line)
        if not m or not QUEUE_NAME.fullmatch(m.group(1)):
            continue
        try:
            obj = json.loads(lines[i + 1]) if i + 1 < len(lines) else None
        except ValueError:
            obj = None
        items.append((m.group(1), int(m.group(2)), obj if isinstance(obj, dict) else None))
    return sorted(items, key=lambda x: (x[1], x[0]))


def read_queue(adb, serial: str) -> tuple[list[tuple[str, int, dict | None]] | None, str]:
    """(queue, reason it could not be read). The reason never quotes stdout: that holds SMS."""
    code, out, err = su(adb, serial, LIST_QUEUE)
    queue = parse_queue(out)
    if queue is not None:
        return queue, ""
    first = next((line.strip() for line in err.splitlines() if line.strip()), "")
    return None, first[:120] or f"incomplete listing, exit {code}"


def queue_remove(adb, serial: str, names: list[str]) -> None:
    names = [n for n in names if QUEUE_NAME.fullmatch(n)]
    for i in range(0, len(names), 40):
        su(adb, serial, f"cd {QUEUE_DIR} && rm -f {' '.join(names[i:i + 40])}")


def parse_hook_status(out: str) -> tuple[dict | None, float | None] | None:
    """(the hook's status or None, the phone's boot time in epoch seconds or None);
    None when the answer did not finish."""
    lines = [line.strip() for line in out.split("\n")]
    if "@@END" not in lines:
        return None
    obj, boot = None, None
    for line in lines:
        m = re.fullmatch(r"@@BOOT (\d+) (\d+)", line)
        if m:
            boot = float(int(m.group(1)) - int(m.group(2)))
        elif obj is None and line.startswith("{"):
            try:
                got = json.loads(line)
            except ValueError:
                continue
            obj = got if isinstance(got, dict) else None
    return obj, boot


def _hook_word(v: object, default: str) -> str:
    return v if isinstance(v, str) and HOOK_WORD.fullmatch(v) else default


def hook_view(obj: dict | None, boot: float | None, su_ok: bool, inbox: str | None,
              unlocked: Callable[[], bool]) -> tuple[str, str]:
    """(state, reason) of a phone's SMS forwarding for the console.

    live: the hook takes texts as they arrive, also before the first unlock after a restart.
    unlocked: texts go out only once the phone was unlocked (by the hook after the unlock,
    or from the inbox, which the forwarder reads without the hook). off: none go out."""
    at = obj.get("at") if isinstance(obj, dict) else None
    fresh = isinstance(at, (int, float)) and not isinstance(at, bool) and (boot is None or at / 1000 >= boot - 120)
    reason = "no_hook" if su_ok else "no_root"
    if fresh:
        state = obj.get("state")
        if state in ("live", "unlocked"):
            return state, _hook_word(obj.get("reason"), "ok" if state == "live" else "unknown")
        reason = _hook_word(obj.get("reason"), "unknown")
    # The hook takes nothing: the inbox still does after the unlock, if it can be read then.
    if inbox == "error" and unlocked():
        return "off", "inbox"
    return "unlocked", reason


def hook_report(serial: str, model: str, state: str, reason: str, obj: dict | None) -> dict:
    """What the agent is told about one phone: no text, number or name of anyone."""
    def text(v: object, cap: int = 40) -> str:
        s = v if isinstance(v, str) else ""
        return "".join(ch for ch in s if ch.isprintable())[:cap].strip()

    def labels(v: object) -> list[str]:
        return [text(x, 80) for x in v][:8] if isinstance(v, list) else []

    o = obj if isinstance(obj, dict) else {}
    sdk = o.get("sdk")
    return {
        "serial": serial, "device": text(model, 64), "state": state, "reason": reason,
        "android": text(o.get("release"), 16), "sdk": sdk if isinstance(sdk, int) and not isinstance(sdk, bool) else 0,
        "rom": text(o.get("rom")), "chip": text(o.get("chip")),
        "unlocked_hooks": labels(o.get("unlocked")), "locked_hooks": labels(o.get("locked")),
        "locked_kind": _hook_word(o.get("locked_kind"), ""), "block": _hook_word(o.get("block"), ""),
    }


def report_hook_status(payload: dict) -> int:
    """Hand one phone's SMS forwarding status to the agent. The HTTP status (0: no answer)."""
    status, _ = agent_request("/calls/api/sms/hook-status", payload, HEALTH_TIMEOUT)
    return status


def parse_inbox_ids(out: str) -> list[tuple[int, int]] | None:
    """[(_id, date)] of an `_id:date` listing, each from a whole line; None on error."""
    rows = []
    for line in out.split("\n"):
        m = INBOX_ID_ROW.fullmatch(line.strip())
        if m:
            rows.append((int(m.group(1)), int(m.group(2))))
    if rows:
        return rows
    return [] if "No result found" in out else None


def parse_inbox_row(out: str, want_id: int, want_date: int) -> dict | str | None:
    """The one row of INBOX_ONE_QUERY for message `want_id` received at `want_date`: the first
    row of the output (anything printed before it is passed over) must say that _id and date;
    the address may run over lines, and the body is the last column and keeps every line that
    follows, whatever it looks like. `sent` is the sender's time (date_sent), 0 when the row
    does not say. GONE when there is no such message any more; None on error or when the row
    is another one."""
    head = re.compile(rf"Row: \d+ _id={int(want_id)}, address=(.*?), date={int(want_date)}, "
                      r"(?:date_sent=(-?\d+|NULL), )?sub_id=(-?\d+|NULL), body=", re.S)
    first = out.find("Row: ")
    if first < 0:
        return GONE if "No result found" in out else None
    m = head.match(out, first)
    if not m:
        return None
    body = out[m.end():]
    if body.endswith("\n"):
        body = body[:-1]
    addr = m.group(1)
    sent = m.group(2)
    return {
        "id": int(want_id),
        "addr": "" if addr == "NULL" else addr,
        "date": int(want_date),
        "sent": int(sent) if sent and sent != "NULL" else 0,
        "sub": None if m.group(3) == "NULL" else int(m.group(3)),
        "body": "" if body == "NULL" else body,
    }


def _inbox_query(adb, serial: str, query: str, cond: str, parse, timeout: float = 30):
    """Run `query` with the condition `cond` through the shell, then through su when the
    shell's answer does not read (parse gives None)."""
    _, out, _ = adb(["-s", serial, "shell", query.format(where=f"'{cond}'")], timeout)
    got = parse(out)
    if got is None and USE_SU:
        _, out, _ = su(adb, serial, query.format(where=f'"{cond}"'), timeout)
        got = parse(out)
    return got


def inbox_ids_after(adb, serial: str, last_id: int, last_date: int) -> list[tuple[int, int]] | None:
    """[(_id, date)] of the inbox past the cursor. `date>` also catches a reused _id after a deletion."""
    cond = f"_id>{int(last_id)} OR date>{int(last_date)}"
    return _inbox_query(adb, serial, INBOX_IDS_QUERY, cond, parse_inbox_ids)


def inbox_row(adb, serial: str, msg_id: int, date: int) -> dict | str | None:
    """Message `msg_id` of the inbox ([parse_inbox_row])."""
    return _inbox_query(adb, serial, INBOX_ONE_QUERY, f"_id={int(msg_id)}",
                        lambda out: parse_inbox_row(out, msg_id, date))


def inbox_max(adb, serial: str) -> tuple[int, int] | None:
    """(max _id, max date) of the inbox; None if unreadable (e.g. not unlocked since boot)."""
    runners = [lambda: adb(["-s", serial, "shell", INBOX_MAX_QUERY], 60)]
    if USE_SU:
        runners.append(lambda: su(adb, serial, INBOX_MAX_QUERY, 60))
    for runner in runners:
        _, out, _ = runner()
        pairs = parse_inbox_ids(out)
        if pairs:
            return max(a for a, _ in pairs), max(b for _, b in pairs)
        if pairs is not None:
            return 0, 0
    return None


def parse_sims(out: str) -> tuple[dict[int, str], list[str]] | None:
    """({subscription id: label}, [labels of the SIMs in a slot]); None on error."""
    rows = SIM_ROW.findall(out)
    if not rows:
        return None
    subs: dict[int, str] = {}
    active: list[str] = []
    for sub_id, slot, iccid, number, carrier in rows:
        number = "" if number == "NULL" else number.strip()
        carrier = "" if carrier == "NULL" else carrier.strip()
        label = SIM_NUMBERS.get(iccid.strip().upper()) or number or carrier
        if label:
            subs[int(sub_id)] = label
            if int(slot) >= 0 and label not in active:
                active.append(label)
    return subs, active


def read_sims(adb, serial: str) -> tuple[dict[int, str], list[str]] | None:
    # Recent Android versions refuse this table to the shell user; root may read it.
    got = parse_sims(adb(["-s", serial, "shell", SIM_QUERY], 30)[1])
    if got is None and USE_SU:
        got = parse_sims(su(adb, serial, SIM_QUERY, 30)[1])
    return got


# --- message ---------------------------------------------------------------------------

def norm_sender(s: str) -> str:
    """Sender as compared for de-duplication: the whole number, only the marks between its
    digits ("+886 912-345 678" is "+886912345678"); a name exactly as given, less the
    spaces around it. Both sources take it from the same field of the message."""
    t = (s or "").strip()
    if re.fullmatch(r"\+?[0-9][0-9 ()./-]*", t):
        return ("+" if t.startswith("+") else "") + re.sub(r"\D", "", t)
    return t


def norm_body(s: str) -> str:
    """Text as compared for de-duplication: exactly as received, less the spaces around it.
    No case, space or Unicode folding: two texts are the same only when every character is."""
    return (s or "").strip()


def sms_key(serial: str, sender: str, body: str) -> str:
    """Fingerprint of phone + sender + text. Each part goes in with its length in front, so
    no two different triples (a tab in a name, say) read the same."""
    raw = b"".join(b"%d:%s" % (len(p), p) for p in
                   (x.encode("utf-8") for x in (serial, norm_sender(sender), norm_body(body))))
    return hashlib.sha256(raw).hexdigest()[:24]


def sms_ref(src: str, key: str, ident: str) -> str:
    """What the agent knows one SMS by: the source on the phone that read it (`hook` or
    `inbox`, before the first ':'), its dedup key and its id on that source. Sending it
    again (the notification failed) gives the same ref; two messages are two refs, even
    with the same words. The agent takes the same text under another ref as a copy only
    from the other source and with the same sent time."""
    return f"{src}:{key}-{ident}"


def mask_sender(sender: str) -> str:
    """Sender for the log: the last four digits of a number, or only the length of a name."""
    digits = re.sub(r"\D", "", sender or "")
    if len(digits) >= 7:
        return "..." + digits[-4:]
    return f"[{len(sender or '')} chars]"


def format_stamp(ts: float, tz: dt.tzinfo | None = None) -> str:
    """A receive time: in the agent's zone when it is known, else this machine's."""
    if tz is not None:
        return dt.datetime.fromtimestamp(ts, tz).strftime("%Y-%m-%d %H:%M")
    return time.strftime("%Y-%m-%d %H:%M", time.localtime(ts))


def format_sms(lang: str, sender: str, line: str, body: str, serial: str, model: str,
               received_ms: int, now: float, tz: dt.tzinfo | None = None) -> tuple[str, str]:
    """(title, text) of the notification for one SMS. `tz` = the agent's time zone."""
    t = TEXTS.get(lang) or TEXTS["en"]
    sep = t["sep"]
    if len(body) > BODY_MAX:
        body = body[:BODY_MAX] + "… " + t["truncated"]
    # The sender, the numbers and the text come from outside: one line each, and the lines of
    # the text carry a bar, so none of it can pass for a label of ours.
    sender, line, model, serial = (" ".join(x.split()) for x in (sender, line, model, serial))
    first, *more = body.splitlines() or [""]
    out = [f"{t['from']}{sep}{sender or t['unknown']}"]
    if line:
        out.append(f"{t['to']}{sep}{line}")
    out.append(f"{t['text']}{sep}{first}")
    out.extend(f"│ {x}" for x in more)
    if received_ms and now - received_ms / 1000 > LATE_SEC:
        stamp = format_stamp(received_ms / 1000, tz)
        out.append(f"{t['received']}{sep}{stamp} ({t['late']})")
    out.append(f"{t['device']}{sep}{model} ({serial})" if model else f"{t['device']}{sep}{serial}")
    return t["title"], "\n".join(out)


def format_flood(lang: str, serial: str, model: str, count: int) -> tuple[str, str]:
    t = TEXTS.get(lang) or TEXTS["en"]
    device = f"{model} ({serial})" if model else serial
    return t["flood_title"], t["flood"].format(device=device, count=count)


def format_skipped(lang: str, serial: str, model: str, received_ms: int,
                   tz: dt.tzinfo | None = None) -> tuple[str, str]:
    """A message that could never be read from the inbox: the owner looks on the phone."""
    t = TEXTS.get(lang) or TEXTS["en"]
    device = f"{model} ({serial})" if model else serial
    received = format_stamp(received_ms / 1000, tz) if received_ms else t["unknown"]
    return t["flood_title"], t["skipped"].format(device=device, received=received)


# --- forwarder -------------------------------------------------------------------------

class Forwarder:
    def __init__(self, adb=None, deliver_fn=deliver, in_call=agent_in_call,
                 lang: Callable[[], str | None] | None = None,
                 zone: Callable[[], dt.tzinfo | None] | None = None, dry_run: bool = False,
                 report_fn: Callable[[dict], int] = report_hook_status) -> None:
        self.adb = adb or Adb(agent_adb_path)
        self.deliver = deliver_fn
        self.report = report_fn
        # serial -> next read of its hook status; serial -> (what was last sent, when)
        self.next_hook: dict[str, float] = {}
        self.hook_sent: dict[str, tuple[str, float]] = {}
        self.hook_paused_until = 0.0  # an agent without the status route
        self.in_call = in_call
        self.lang = lang or Language(SMS_LANG, agent_language).code
        self.zone = zone or AgentZone(agent_utc_offset).get
        self.dry = dry_run
        self.state = read_json(STATE)
        self.state.setdefault("phones", {})
        # What older versions kept: `dedup` matched by the words alone, `sent` without the
        # source. Neither can tell two texts apart well enough; both are dropped.
        old = [self.state.pop(k, None) for k in ("dedup", "sent")]
        if not isinstance(self.state.get("forwarded"), dict):
            self.state["forwarded"] = {}
        self.dirty = any(v is not None for v in old)
        self.present: dict[str, str] = {}
        self.status: dict[str, dict] = {}
        self.sims: dict[str, tuple[float, dict[int, str], list[str]]] = {}
        self.sim_retry: dict[str, float] = {}
        self.queue_fail: dict[str, tuple[int, float]] = {}
        # (serial, _id) -> inbox polls in a row the message could not be read on.
        self.row_fail: dict[tuple[str, int], int] = {}
        self.warned: dict[str, float] = {}
        # serial -> (do not ask again before, True/False/None). None: the check did not answer.
        self.edition_at: dict[str, tuple[float, bool | None]] = {}
        self.was_ready: set[str] = set()
        # Phones whose retail name was read this process. A saved code is replaced once.
        self.model_checked: set[str] = set()
        self.next_adb = self.next_devices = self.next_inbox = 0.0
        self.next_beat = time.time() + BEAT_SEC
        self.last_send = 0.0
        self.sends = 0
        self.started = time.time()
        self.sent_total = 0
        self.last_forward = 0.0
        self.notify_ok: bool | None = None
        self.notify_error = ""

    def warn(self, key: str, msg: str, every: float = 600) -> None:
        now = time.time()
        if now - self.warned.get(key, 0) >= every:
            self.warned[key] = now
            log(msg)

    def note_model(self, serial: str) -> None:
        """Read the retail name once per phone this process, and replace a saved code."""
        if serial in self.model_checked:
            return
        name = phone_model(self.adb, serial)
        self.model_checked.add(serial)
        if not name or name == self.phone(serial).get("model"):
            return
        self.phone(serial)["model"] = name
        self.dirty = True

    def skip_standalone(self, serial: str, fresh: bool = False) -> bool:
        """True when this phone runs the phone-only edition (or is not yet identified) and must
        not be touched.

        The check is cached (SIM_RETRY_SEC, shorter when it did not answer) and run again
        when the phone comes back. A hit does not read the queue, the inbox, or report
        hook status: that edition forwards texts itself, only if its owner turned that on. When the check could not tell yet,
        a phone known to be standalone — or one never seeded yet — also waits rather than
        having its queue wiped before its edition is known.
        """
        now = time.time()
        ph = self.phone(serial)
        cached = self.edition_at.get(serial)
        if fresh or not cached or now >= cached[0]:
            hit = detect_standalone(self.adb, serial)
            wait = SIM_RETRY_SEC if hit is not None else HOOK_SEC
            self.edition_at[serial] = (now + wait, hit)
        else:
            hit = cached[1]
        st = self.status.setdefault(serial, {})
        if hit is False:
            if ph.pop("standalone", None) is not None:
                self.dirty = True
            st.pop("standalone", None)
            return False
        if hit is None:
            if ph.get("standalone"):
                st["standalone"] = True
                return True
            return not ph.get("seeded")
        if ph.get("standalone") is not True:
            ph["standalone"] = True
            self.dirty = True
        st["standalone"] = True
        self.warn(f"{serial}:standalone",
                  f"{serial}: standalone edition; SMS queue, inbox and hook status are left untouched")
        return True

    def phone(self, serial: str) -> dict:
        return self.state["phones"].setdefault(serial, {})

    def line_for(self, serial: str, sub: int | None) -> str:
        """Label of the SIM a message arrived on; '' when the phone does not tell."""
        now = time.time()
        cached = self.sims.get(serial)
        stale = not cached or now - cached[0] > SIM_SEC or (sub is not None and sub not in cached[1])
        if stale and now >= self.sim_retry.get(serial, 0):
            got = read_sims(self.adb, serial)
            if got:
                cached = (now, got[0], got[1])
                self.sims[serial] = cached
            else:
                self.sim_retry[serial] = now + SIM_RETRY_SEC
        if not cached:
            return ""
        if sub is not None and sub in cached[1]:
            return cached[1][sub]
        return ", ".join(cached[2])

    def records(self, key: str) -> list[dict]:
        """What was forwarded of one phone + sender + text: {"sent": the sent time in ms (0: not
        known), "at": when it was forwarded, "src": "hook" or "inbox", "id": its id there,
        "copy": "<src>/<id>" of the later copy it stood for, "" while it stood for none, or
        COPY_AT_AGENT: the agent already had it (a copy itself, never one to match against)}."""
        got = self.state["forwarded"].get(key)
        out: list[dict] = []
        for e in got if isinstance(got, list) else []:
            if (isinstance(e, dict) and isinstance(e.get("sent"), int) and isinstance(e.get("at"), int)
                    and isinstance(e.get("src"), str) and isinstance(e.get("id"), str)):
                out.append({"sent": e["sent"], "at": e["at"], "src": e["src"], "id": e["id"],
                            "copy": str(e.get("copy") or "")})
        return out

    def copy_of(self, key: str, src: str, ident: str, sent_ms: int, now: float) -> str | None:
        """Why this message was forwarded already, or None when it is a message of its own.

        One message is the same phone, sender (whole number), text (every character) and
        sent time (within SENT_MATCH_MS); without a sent time on either side nothing is
        matched. A copy only ever comes from the other source: the hook took it and the inbox
        has it too, also when the messages app wrote the inbox row days later (at the first
        unlock after a restart, with a new row id). On one source, another id is another
        message, even with the same words in the same second, however late its row was
        written. A message forwarded stands for one copy only, the one with the same sent
        time first, else the nearest: two texts alike to the second are forwarded twice, and
        two copies of them are skipped, not more."""
        records = self.records(key)
        here = f"{src}/{ident}"
        for r in records:
            if now - r["at"] < SENT_KEEP_SEC and ((r["src"] == src and r["id"] == ident) or r["copy"] == here):
                return "the same message read again"
        if not sent_ms:
            return None
        free = [r for r in records
                if now - r["at"] < SENT_KEEP_SEC and not r["copy"] and r["sent"] and r["src"] != src
                and abs(r["sent"] - sent_ms) <= SENT_MATCH_MS]
        if not free:
            return None
        r = min(free, key=lambda r: abs(r["sent"] - sent_ms))
        r["copy"] = here
        self.state["forwarded"][key] = records
        self.dirty = True
        self.save()
        return f"a copy of {r['src']}={r['id'].split('@')[0]} (same sender, text and sent time)"

    def remember(self, key: str, sent_ms: int, now: float, src: str, ident: str, copy: str = "") -> None:
        records = self.records(key)
        records.append({"sent": int(sent_ms) if sent_ms >= SENT_MIN_MS else 0, "at": int(now),
                        "src": src, "id": ident, "copy": copy})
        self.state["forwarded"][key] = records[-SENT_PER_KEY:]

    def prune_forwarded(self, now: float) -> None:
        kept_all = self.state["forwarded"]
        for key in list(kept_all):
            kept = [r for r in self.records(key) if now - r["at"] < SENT_KEEP_SEC]
            if kept != kept_all[key]:
                self.dirty = True
                if kept:
                    kept_all[key] = kept
                else:
                    del kept_all[key]
        if len(kept_all) > SENT_MAX:
            newest = lambda k: max(r["at"] for r in kept_all[k])
            for key in sorted(kept_all, key=newest)[:len(kept_all) - SENT_MAX]:
                del kept_all[key]
            self.dirty = True

    def forward(self, serial: str, src: str, ref: str, sender: str, body: str,
                received_ms: int, sub: int | None, sent_ms: int = 0) -> bool:
        """True once delivered (or already delivered, or a copy of one); False = try again later.
        `sent_ms`: the sender's time of the message, 0 when not known."""
        key = sms_key(serial, sender, body)
        who = mask_sender(sender)
        now = time.time()
        sent_ms = sent_ms if sent_ms >= SENT_MIN_MS else 0
        received_ms = int(received_ms or 0)
        # One message on its source: a hook file is named after the message itself, an inbox
        # row id can be handed out again after the newest row was deleted.
        ident = ref if src == "hook" else f"{ref}@{received_ms}"
        held_s = (received_ms - sent_ms) / 1000 if sent_ms and received_ms else 0
        why = self.copy_of(key, src, ident, sent_ms, now)
        if why:
            # No sender, not even a part of the number: the source and its id are enough.
            held = f", written {held_s / 3600:.0f} h after it was sent" if held_s > HELD_SEC else ""
            log(f"skip {serial} {src}={ref}: {why}{held}")
            return True
        if self.dry:
            log(f"dry-run would forward {serial} {src}={ref} from={who} len={len(body)}")
            return True
        if self.sends >= SENDS_PER_TICK:
            return False
        lang = self.lang()
        if not lang:
            # Not in a guessed language: the message stays and is tried again.
            self.warn("lang", "the agent's language is not known yet; messages wait for it "
                              f"(at most {int(LANG_WAIT_SEC)} s, then English)", 300)
            return False
        wait = SEND_GAP_SEC - (time.time() - self.last_send)
        if wait > 0:
            time.sleep(wait)
        late = bool(received_ms) and time.time() - received_ms / 1000 > LATE_SEC
        line = self.line_for(serial, sub)
        model = self.phone(serial).get("model", "")
        title, text = format_sms(lang, sender, line, body, serial, model, received_ms, time.time(),
                                 self.zone() if late else None)
        parts = {"to": line, "serial": serial, "device": model, "received_ms": received_ms,
                 "ref": sms_ref(src, key, ident), "sub_id": sub}
        if sent_ms:
            parts["sent_ms"] = sent_ms
        ok, via = self.deliver(title, text, sender, body, **parts)
        self.last_send = time.time()
        self.sends += 1
        if not self.note_delivery(ok, via, f"{serial} {src}={ref}"):
            return False
        if via == VIA_AGENT_COPY:
            # The agent took it as a copy of one it has: handled, and kept so it is not sent
            # again, but it stands for no other message.
            self.remember(key, sent_ms, time.time(), src, ident, COPY_AT_AGENT)
            self.dirty = True
            self.save()
            log(f"skip {serial} {src}={ref}: the agent already has it (a copy of one it took)")
            return True
        self.remember(key, sent_ms, time.time(), src, ident)
        self.dirty = True
        self.save()
        self.sent_total += 1
        self.last_forward = time.time()
        age = int(time.time() - received_ms / 1000) if received_ms else -1
        held = f" held_h={held_s / 3600:.0f}" if held_s > HELD_SEC else ""
        log(f"forwarded {serial} {src}={ref} via={via} from={who} age_s={age}{held}")
        return True

    def note_delivery(self, ok: bool, via: str, what: str) -> bool:
        """Remember how the last delivery went (health.json shows it) and say why when it failed."""
        self.notify_ok = ok
        self.notify_error = "" if ok else via
        if not ok:
            self.warn("deliver", f"ERROR deliver failed {what}: {via}; will retry", 120)
        return ok

    def queue_items(self, serial: str) -> list[tuple[str, int, dict | None]] | None:
        """The phone's hook queue; None while it cannot be read (no root, no answer)."""
        st = self.status.setdefault(serial, {})
        if not USE_SU:
            st["queue"] = "off"
            return None
        now = time.time()
        fails, retry_at = self.queue_fail.get(serial, (0, 0.0))
        if now < retry_at:
            return None
        queue, why = read_queue(self.adb, serial)
        if queue is None:
            fails = min(fails + 1, 10)
            self.queue_fail[serial] = (fails, now + min(PUSH_SEC * 2 ** fails, QUEUE_RETRY_MAX_SEC))
            st["queue"] = "unavailable"
            self.warn(f"{serial}:queue", f"hook queue {serial} not readable ({why}); "
                                         "the inbox is still polled", 3600)
            return None
        self.queue_fail.pop(serial, None)
        st["queue"] = len(queue)
        return queue

    def seed(self, serial: str) -> None:
        """First sight of a phone: skip whatever is already queued or in the inbox."""
        queue = self.queue_items(serial)
        mx = inbox_max(self.adb, serial)
        if mx == (0, 0) and not ce_unlocked(self.adb, serial):
            mx = None  # an empty answer from a locked phone is not a real empty inbox
        skipped = "unreadable" if queue is None else len(queue)
        if self.dry:
            log(f"dry-run seed {serial}: would skip queue={skipped} inbox_cursor={mx}")
            return
        ph = self.phone(serial)
        if queue is not None:
            queue_remove(self.adb, serial, [name for name, _, _ in queue])
            ph["queue_seeded"] = True
        ph["seeded"] = True
        ph["seeded_at"] = iso(time.time())
        if mx:
            ph["inbox_id"], ph["inbox_date"] = mx
        self.dirty = True
        log(f"seed {serial} ({ph.get('model', '')}) skipped_queue={skipped} inbox_cursor={mx} (no backlog)")

    def drain_queue(self, serial: str) -> None:
        queue = self.queue_items(serial)
        if queue is None:
            return
        ph = self.phone(serial)
        if not ph.get("queue_seeded"):
            # The queue became readable after the phone was first seen: same rule, no backlog.
            if self.dry:
                log(f"dry-run hook queue {serial}: first read, would skip {len(queue)} file(s)")
                return
            queue_remove(self.adb, serial, [name for name, _, _ in queue])
            ph["queue_seeded"] = True
            self.dirty = True
            log(f"hook queue {serial}: first read, skipped {len(queue)} file(s) (no backlog)")
            return
        for name, mtime, obj in queue:
            if obj is None:
                log(f"WARN queue {serial} {name}: not JSON, dropped")
                if not self.dry:
                    queue_remove(self.adb, serial, [name])
                continue
            sender, body = str(obj.get("addr") or ""), str(obj.get("body") or "")
            sub = obj.get("sub")
            sub = sub if isinstance(sub, int) and not isinstance(sub, bool) and sub >= 0 else None
            ts = obj.get("ts")  # the sender's time, from the message itself
            sent = ts if isinstance(ts, int) and not isinstance(ts, bool) else 0
            if not self.forward(serial, "hook", name[:12], sender, body, mtime * 1000, sub, sent):
                break
            if not self.dry:
                queue_remove(self.adb, serial, [name])

    def poll_inbox(self, serial: str) -> None:
        ph = self.phone(serial)
        st = self.status.setdefault(serial, {})
        if ph.get("inbox_id") is None:
            mx = inbox_max(self.adb, serial)
            if mx is None:
                st["inbox"] = "error"
                self.warn(f"{serial}:inbox", f"WARN inbox {serial} unreadable "
                                             "(locked since boot, or not allowed for adb on this phone)")
            elif (mx != (0, 0) or ce_unlocked(self.adb, serial)) and not self.dry:
                ph["inbox_id"], ph["inbox_date"] = mx
                self.dirty = True
                st["inbox"] = "ok"
                log(f"inbox cursor {serial} seeded _id={mx[0]} (no backlog)")
            return
        rows = inbox_ids_after(self.adb, serial, ph["inbox_id"], ph.get("inbox_date", 0))
        if rows is None:
            st["inbox"] = "error"
            self.warn(f"{serial}:inbox", f"WARN inbox {serial} unreadable "
                                         "(locked since boot, or not allowed for adb on this phone)")
            return
        st["inbox"] = "ok"
        if len(rows) > FLOOD_CAP:
            lang = None if self.dry else self.lang()
            if not self.dry and not lang:
                return  # the rows stay; skipped and reported once the language is known
            log(f"WARN inbox {serial}: {len(rows)} rows past the cursor at once; skipped (no backlog)")
            if self.dry:
                return
            ph["inbox_id"] = max([ph["inbox_id"]] + [i for i, _ in rows])
            ph["inbox_date"] = max([ph.get("inbox_date", 0)] + [d for _, d in rows])
            self.dirty = True
            ok, via = self.deliver(*format_flood(lang or "en", serial, ph.get("model", ""), len(rows)))
            self.note_delivery(ok, via, f"flood notice {serial}")
            return
        for msg_id, date in rows:
            r = inbox_row(self.adb, serial, msg_id, date)
            if r is None:
                fails = self.row_fail.get((serial, msg_id), 0) + 1
                if fails < INBOX_ROW_TRIES:
                    self.row_fail[(serial, msg_id)] = fails
                    st["inbox"] = "error"
                    self.warn(f"{serial}:inbox", f"WARN inbox {serial}: message {msg_id} unreadable; tried again later")
                    break
                # Never readable: the messages after it still go out.
                self.row_fail.pop((serial, msg_id), None)
                log(f"WARN inbox {serial}: message {msg_id} unreadable {fails} times in a row; skipped")
                if not self.dry:
                    lang = self.lang() or "en"
                    ok, via = self.deliver(*format_skipped(lang, serial, ph.get("model", ""), date, self.zone()))
                    self.note_delivery(ok, via, f"skipped notice {serial}")
            else:
                self.row_fail.pop((serial, msg_id), None)
                if r != GONE and not self.forward(serial, "inbox", str(msg_id), r["addr"], r["body"], date, r["sub"],
                                                  r["sent"]):
                    break
            ph["inbox_id"] = max(ph["inbox_id"], msg_id)
            ph["inbox_date"] = max(ph.get("inbox_date", 0), date)
            self.dirty = True

    def check_hook(self, serial: str) -> None:
        """Read what the phone's SMS hook found at boot and tell the agent (for the console)."""
        now = time.time()
        if now < self.next_hook.get(serial, 0):
            return
        self.next_hook[serial] = now + HOOK_SEC
        obj, boot, su_ok = None, None, False
        if USE_SU:
            code, out, _ = su(self.adb, serial, HOOK_READ)
            parsed = parse_hook_status(out)
            if parsed is None and code == 0:
                return  # an answer cut short says nothing: read again next time
            if parsed is not None:
                (obj, boot), su_ok = parsed, True
        st = self.status.setdefault(serial, {})
        state, reason = hook_view(obj, boot, su_ok, st.get("inbox"), lambda: ce_unlocked(self.adb, serial))
        st["sms_hook"] = state
        st["sms_hook_reason"] = reason
        if self.dry or now < self.hook_paused_until:
            return
        payload = hook_report(serial, self.phone(serial).get("model", ""), state, reason, obj)
        key = json.dumps(payload, sort_keys=True)
        last = self.hook_sent.get(serial)
        if last and last[0] == key and now - last[1] < HOOK_REPORT_SEC:
            return
        status = self.report(payload)
        if status == 200:
            if not last or last[0] != key:
                log(f"sms hook {serial}: {state} ({reason})")
            self.hook_sent[serial] = (key, now)
        elif status in (404, 405):
            # An older agent: it has nowhere to show it. Asked again in an hour.
            self.hook_paused_until = now + 3600
            self.warn("hook-report", "the agent does not take SMS hook status (older version); "
                                     "forwarding is not affected", 3600)

    def tick(self) -> None:
        now = time.time()
        self.sends = 0
        if isinstance(self.adb, Adb) and now >= self.next_adb:
            self.adb.refresh()
            self.next_adb = now + (ADB_REFRESH_SEC if self.adb.path else DEVICES_SEC)
        no_adb = isinstance(self.adb, Adb) and not self.adb.path
        if no_adb:
            self.warn("adb", "WARN adb not found: install Android platform-tools or set ADB_BIN")
        if now >= self.next_devices:
            found = adb_devices(self.adb)
            if found is None:
                if not no_adb:
                    self.warn("devices", "WARN adb devices failed")
            else:
                self.present = found
            self.next_devices = now + DEVICES_SEC
        ready = select_ready(self.present, SERIALS)
        for s in ready:
            fresh = s not in self.was_ready
            try:
                standalone = self.skip_standalone(s, fresh=fresh)
                self.note_model(s)
                if standalone:
                    continue
                ph = self.phone(s)
                if ph.get("seeded"):
                    self.drain_queue(s)
                else:
                    self.seed(s)
            except Exception as e:
                self.warn(f"{s}:tick", f"ERROR {s} {err_tag(e)}")
            if self.status.get(s, {}).get("standalone"):
                continue
            try:
                self.check_hook(s)
            except Exception as e:
                self.warn(f"{s}:hook", f"ERROR hook status {s} {err_tag(e)}")
        self.was_ready = set(ready)
        if now >= self.next_inbox:
            if self.in_call():
                self.next_inbox = now + IN_CALL_RECHECK_SEC
            else:
                self.next_inbox = now + INBOX_SEC
                for s in ready:
                    if self.status.get(s, {}).get("standalone"):
                        continue
                    if self.phone(s).get("seeded"):
                        try:
                            self.poll_inbox(s)
                        except Exception as e:
                            self.warn(f"{s}:inbox-x", f"ERROR inbox {s} {err_tag(e)}")
        self.prune_forwarded(now)
        self.save()
        self.write_health()
        if now >= self.next_beat:
            self.next_beat = now + BEAT_SEC
            parts = []
            for s in ready:
                st = self.status.get(s, {})
                if st.get("standalone"):
                    parts.append(f"{s} standalone")
                else:
                    parts.append(f"{s} queue={st.get('queue')} inbox_id={self.phone(s).get('inbox_id')}")
            log(f"alive phones={len(ready)} sent_total={self.sent_total} | " + " | ".join(parts))

    def save(self) -> None:
        if self.dirty and not self.dry:
            write_json(STATE, self.state)
            self.dirty = False

    def write_health(self) -> None:
        if self.dry:
            return
        phones = {}
        for s in list(dict.fromkeys([*self.state["phones"], *self.present])):
            if SERIALS and s not in SERIALS:
                continue
            ph = self.state["phones"].get(s) or {}
            phones[s] = {"adb": self.present.get(s, "absent"), "model": ph.get("model", ""),
                         "seeded": bool(ph.get("seeded")), "inbox_id": ph.get("inbox_id"),
                         **self.status.get(s, {})}
        try:
            write_json(HEALTH, {
                "pid": os.getpid(), "started_at": iso(self.started), "cycle_at": iso(time.time()),
                "sent_total": self.sent_total,
                "last_forward_at": iso(self.last_forward) if self.last_forward else None,
                "notify_ok": self.notify_ok, "phones": phones,
                # Why the last delivery failed (empty when it did not), e.g. a 401 from a console password.
                "notify_error": self.notify_error,
                "agent_auth_rejected": self.notify_error.startswith("agent:401"),
            })
        except OSError:
            pass


def acquire_lock():
    """An open, exclusively locked file; None when another instance holds it."""
    LOCK.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    f = open(LOCK, "a+b")
    try:
        if os.name == "nt":
            import msvcrt

            f.seek(0)
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(f.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        f.close()
        return None
    return f


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(
        description="Forward SMS from USB-connected Android phones to the Bageo "
                    "notification channels. Settings are environment variables; see README.md.")
    parser.add_argument("--once", action="store_true", help="run one cycle and exit")
    parser.add_argument("--dry-run", action="store_true",
                        help="run one cycle without sending, deleting or saving anything")
    args = parser.parse_args(argv)
    lock = None
    if not args.dry_run:
        lock = acquire_lock()
        if lock is None:
            log("another sms_forward.py holds the lock; exit")
            return 0
    fw = Forwarder(dry_run=args.dry_run)
    url = urllib.parse.urlsplit(AGENT_URL)
    agent = f"{url.scheme}://{url.netloc.rpartition('@')[2]}"  # without any user:password part
    log(f"start pid={os.getpid()} dry_run={args.dry_run} once={args.once} "
        f"agent={agent} token={'yes' if AGENT_TOKEN else 'no'} "
        f"lang={SMS_LANG or 'agent'} serials={','.join(SERIALS) or 'all'} su={'on' if USE_SU else 'off'} "
        f"home={HOME}")
    if HOME_IS_OLD:
        log(f"using the folder from before the rename to Bageo ({HOME}); "
            "move it to ~/.bageo-call/sms to use the new name")
    fw.write_health()
    try:
        while True:
            try:
                fw.tick()
            except Exception as e:
                log(f"tick error {err_tag(e)}")
            if args.once or args.dry_run:
                return 0
            time.sleep(PUSH_SEC)
    except KeyboardInterrupt:
        log("stopped")
        return 0
    finally:
        if lock is not None:
            lock.close()


if __name__ == "__main__":
    try:
        raise SystemExit(main(sys.argv[1:]))
    except SystemExit:
        raise
    except Exception as e:
        log(f"fatal {err_tag(e)}")
        raise
