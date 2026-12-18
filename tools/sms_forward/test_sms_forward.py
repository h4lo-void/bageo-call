# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

"""Offline tests for sms_forward.py.

The phones are fakes that answer like `adb shell`, and the agent is a small HTTP server
on 127.0.0.1 with a port picked by the system. No real adb is run and nothing outside
this machine is contacted. All phone numbers, serials and texts are made up.

    python -m unittest            (from tools/sms_forward)
    python test_sms_forward.py
"""
from __future__ import annotations

import datetime as dt
import http.server
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

# Settings of the machine running the tests must not leak in, and nothing may be written
# to the real state folder: clean the environment before the module reads it.
_TMP = tempfile.mkdtemp(prefix="sms-forward-test-")
for _name in list(os.environ):
    if _name.startswith("SMS_") or _name in ("AGENT_URL", "AGENT_TOKEN", "ADB_BIN"):
        del os.environ[_name]
os.environ["SMS_HOME"] = _TMP
os.environ["AGENT_URL"] = "http://127.0.0.1:9"  # nothing listens there; tests use FakeAgent

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sms_forward as sf  # noqa: E402


def _no_subprocess(cmd, timeout):
    raise AssertionError(f"a test tried to run a real program: {cmd[:2]}")


sf._run = _no_subprocess
sf.SEND_GAP_SEC = 0
sf.print = lambda *args, **kwargs: None  # the log still goes to its file; keep the test output readable

P1, P2 = "TESTSERIAL0001", "TESTSERIAL0002"


def tearDownModule() -> None:
    shutil.rmtree(_TMP, ignore_errors=True)


class FakePhone:
    """Answers the shell commands sms_forward sends to one phone."""

    def __init__(self, model: str, root: bool = True) -> None:
        self.model = model
        self.root = root           # `su` works
        self.unlocked = True       # unlocked since boot
        self.shell_denied = False  # the plain shell may not read the SMS provider
        self.nodir = False         # no hook queue folder
        self.queue: dict[str, tuple[int, str]] = {}
        self.inbox: list[dict] = []
        self.hook_answers = False  # answers the hook status read (older tests leave it unanswered)
        self.hook: str | None = None  # the hook status file, None when there is none
        self.boot = (1700000000, 100)  # (the phone's clock, its uptime) in seconds
        self.market = ""  # retail name; blank means those properties are empty
        self.props: dict[str, str] = {}  # overrides for one getprop key
        self.standalone = False  # the installed app registers phone-only components
        self.modules: dict[str, str] = {}  # module id -> enabled, disabled or absent

    @staticmethod
    def rows(rows: list[dict], sent: bool = True) -> str:
        if not rows:
            return "No result found.\n"
        return "".join(f"Row: {i} _id={r['id']}, address={r['addr']}, date={r['date']}, "
                       + (f"date_sent={r['sent']}, " if sent and "sent" in r else "")
                       + f"sub_id={r['sub']}, body={r['body']}\n" for i, r in enumerate(rows))

    def prop_dump(self) -> str:
        props = {
            "ro.product.marketname": self.market,
            "ro.product.vendor.marketname": "",
            "ro.product.odm.marketname": "",
            "ro.config.marketing_name": "",
            "ro.product.model": self.model,
        }
        props.update(self.props)
        return "".join(f"@@PROP {key} {props.get(key, '')}\n" for key in sf.MODEL_PROPS)

    def run(self, cmd: str, root: bool) -> str:
        if cmd == "getprop ro.product.model":
            return self.model + "\n"
        if cmd == sf.MODEL_QUERY:
            return self.prop_dump()
        if cmd == sf.PKG_PROBE:
            body = ""
            if self.standalone:
                body = ("Service: com.pixelcallai.streamer.BageoModeTileService\n"
                        "Provider: com.pixelcallai.streamer.bageo-modes\n")
            return body + "@@PKG 0\n"
        if cmd == sf.MODULE_PROBE:
            lines = []
            for name in (sf.MODULE_STANDALONE, sf.MODULE_UPLINK):
                state = self.modules.get(name, "absent")
                if state == "absent":
                    lines.append(f"@@MOD {name} absent")
                else:
                    lines.append(f"@@MOD {name} dir")
                    if state == "disabled":
                        lines.append(f"@@MOD {name} disable")
            lines.append("@@END")
            return "\n".join(lines) + "\n"
        if cmd == "getprop sys.user.0.ce_available":
            return "true\n" if self.unlocked else "false\n"
        if sf.HOOK_FILE in cmd:
            if not self.hook_answers:
                return ""
            return (self.hook or "") + f"\n@@BOOT {self.boot[0]} {self.boot[1]}\n@@END\n"
        if "@@FILE" in cmd:
            if self.nodir:
                return "@@NODIR\n"
            return "".join(f"@@FILE {n} {m}\n{j}\n" for n, (m, j) in sorted(self.queue.items())) + "@@END\n"
        if "rm -f" in cmd:
            for name in cmd.split("rm -f", 1)[1].split():
                self.queue.pop(name, None)
            return ""
        if "content://telephony/siminfo" in cmd:
            if not root:
                return "Error while accessing provider:telephony\n"
            return ("Row: 0 _id=3, sim_id=-1, icc_id=8900000000000000003, number=+15555550190, carrier_name=Old\n"
                    "Row: 1 _id=10, sim_id=0, icc_id=8900000000000000010, number=+15555550100, "
                    "carrier_name=Test Mobile\n")
        if "content://sms/inbox" in cmd:
            if self.shell_denied and not root:
                return "Error while accessing provider:sms\njava.lang.SecurityException: denied\n"
            if not self.unlocked:
                return "No result found.\n"
            ids = lambda rows: "".join(f"Row: {i} _id={r['id']}, date={r['date']}\n" for i, r in enumerate(rows)) \
                or "No result found.\n"
            if "--where" not in cmd:
                return ids(self.inbox)
            m = re.search(r"_id>(\d+) OR date>(\d+)", cmd)
            if m:
                assert "--projection _id:date " in cmd, cmd
                last_id, last_date = int(m.group(1)), int(m.group(2))
                return ids(sorted((r for r in self.inbox if r["id"] > last_id or r["date"] > last_date),
                                  key=lambda r: r["id"]))
            m = re.search(r"_id=(\d+)", cmd)
            # Only the columns asked for are printed.
            return self.rows([r for r in self.inbox if r["id"] == int(m.group(1))], "date_sent" in cmd)
        return ""


class FakeAdb:
    def __init__(self, phones: dict[str, FakePhone]) -> None:
        self.phones = phones
        self.states = {s: "device" for s in phones}
        self.cmds: list[tuple[str, str]] = []  # (serial, shell command)

    def __call__(self, args: list[str], timeout: float = 20):
        if args == ["devices"]:
            return 0, "List of devices attached\n" + "".join(f"{s}\t{st}\n" for s, st in self.states.items()) + "\n", ""
        assert args[0] == "-s" and args[2] == "shell" and len(args) == 4, args
        assert "kill-server" not in " ".join(args)
        serial, cmd = args[1], args[3]
        self.cmds.append((serial, cmd))
        phone = self.phones[serial]
        if cmd.startswith("su -c '"):
            if not phone.root:
                return 127, "", "/system/bin/sh: su: inaccessible or not found\n"
            return 0, phone.run(cmd[len("su -c '"):-1], True), ""
        return 0, phone.run(cmd, False), ""

    def su_queue_reads(self, serial: str) -> int:
        return sum(1 for s, c in self.cmds if s == serial and c.startswith("su -c") and "@@FILE" in c)


class FakeAgent:
    """Stands in for the Bageo agent: GET /health and POST /calls/api/notify/send."""

    def __init__(self) -> None:
        self.requests: list[dict] = []
        self.notify: tuple[int, object] = (200, {"ok": True})
        self.health: tuple[int, object] = (200, {"active_call_count": 0, "language": "en"})
        self.hook_reply: tuple[int, object] | None = None  # None: an agent without the route (404)
        agent = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def reply(self, status: int, payload: object) -> None:
                raw = payload.encode() if isinstance(payload, str) else json.dumps(payload).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            def record(self, body: bytes) -> None:
                agent.requests.append({"method": self.command, "path": self.path,
                                       "headers": {k.lower(): v for k, v in self.headers.items()},
                                       "body": body})

            def do_GET(self) -> None:
                self.record(b"")
                if self.path == "/health":
                    self.reply(*agent.health)
                else:
                    self.reply(404, {"error": "not found"})

            def do_POST(self) -> None:
                self.record(self.rfile.read(int(self.headers.get("Content-Length") or 0)))
                if self.path == "/calls/api/notify/send":
                    # A fixed answer, or one picked for the request (a function of its JSON).
                    notify = agent.notify
                    if callable(notify):
                        notify = notify(json.loads(agent.requests[-1]["body"].decode("utf-8")))
                    self.reply(*notify)
                elif self.path == "/calls/api/sms/hook-status" and agent.hook_reply:
                    self.reply(*agent.hook_reply)
                else:
                    self.reply(404, {"error": "not found"})

            def log_message(self, *args) -> None:
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def sent(self) -> list[dict]:
        return [json.loads(r["body"].decode("utf-8")) for r in self.requests if r["method"] == "POST"]

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(5)


def hook_json(addr: str, body: str, sub: int | None = None, ts: int = 1) -> str:
    obj = {"v": 1, "addr": addr, "body": body, "ts": ts}
    if sub is not None:
        obj["sub"] = sub
    return json.dumps(obj, ensure_ascii=False)


def qname(ch: str) -> str:
    return ch * 32 + ".json"


def tick(fw: sf.Forwarder, inbox: bool = True) -> None:
    fw.next_devices = 0
    if inbox:
        fw.next_inbox = 0
    fw.tick()


class Base(unittest.TestCase):
    """Every test gets its own state folder and default settings."""

    def setUp(self) -> None:
        self.home = Path(tempfile.mkdtemp(dir=_TMP))
        for name, value in {
            "STATE": self.home / "state.json", "HEALTH": self.home / "health.json",
            "LOCK": self.home / "sms_forward.lock", "LOG": self.home / "sms_forward.log",
            "SERIALS": [], "SIM_NUMBERS": {}, "USE_SU": True, "FLOOD_CAP": 20,
            "SMS_LANG": "", "AGENT_TOKEN": "", "AGENT_URL": "http://127.0.0.1:9",
            "LOCAL_AGENT_DIRS": [],
        }.items():
            self.patch(name, value)

    def patch(self, name: str, value) -> None:
        p = mock.patch.object(sf, name, value)
        p.start()
        self.addCleanup(p.stop)

    def log_text(self) -> str:
        return sf.LOG.read_text(encoding="utf-8") if sf.LOG.exists() else ""

    def forwarder(self, adb, **kw):
        """A forwarder with a recording delivery; returns (forwarder, sent, switch)."""
        sent: list[tuple[str, str]] = []
        up = {"v": True, "fields": [], "parts": []}

        def deliver(title: str, body: str, sender: str = "", text: str = "", **parts):
            if not up["v"]:
                return False, "agent: no answer"
            sent.append((title, body))
            up["fields"].append((sender, text))
            up["parts"].append(parts)
            return True, "agent:200"

        kw.setdefault("in_call", lambda: False)
        kw.setdefault("lang", lambda: "en")
        kw.setdefault("zone", lambda: None)
        kw.setdefault("report_fn", lambda payload: 200)
        return sf.Forwarder(adb=adb, deliver_fn=deliver, **kw), sent, up


class ParserTests(Base):
    def test_inbox_ids(self) -> None:
        out = "Row: 0 _id=7, date=1700000000111\nRow: 1 _id=9, date=1700000000999\n"
        self.assertEqual(sf.parse_inbox_ids(out), [(7, 1700000000111), (9, 1700000000999)])
        self.assertEqual(sf.parse_inbox_ids("No result found.\n"), [])
        self.assertIsNone(sf.parse_inbox_ids("Error while accessing provider:sms\n"))
        # Only a whole line of numbers is a row.
        self.assertIsNone(sf.parse_inbox_ids("x Row: 0 _id=7, date=1\nRow: 1 _id=8, date=2, body=z\n"))

    def test_inbox_row(self) -> None:
        out = ("Row: 0 _id=7, address=+15555550123, date=1700000000111, sub_id=10, body=first line, x=1\n"
               "Row: 1 _id=8, address=+15555550199, date=1700000000222, sub_id=10, body=z\n")
        r = sf.parse_inbox_row(out, 7, 1700000000111)
        self.assertEqual((r["id"], r["addr"], r["date"], r["sub"]), (7, "+15555550123", 1700000000111, 10))
        self.assertEqual(r["body"], "first line, x=1\nRow: 1 _id=8, address=+15555550199, date=1700000000222, "
                                    "sub_id=10, body=z", "what follows the first row is its text")
        empty = sf.parse_inbox_row("Row: 0 _id=9, address=NULL, date=1700000000999, sub_id=-1, body=NULL\n",
                                   9, 1700000000999)
        self.assertEqual((empty["addr"], empty["body"], empty["sub"]), ("", "", -1))
        self.assertEqual(sf.parse_inbox_row("No result found.\n", 7, 1), sf.GONE)
        self.assertIsNone(sf.parse_inbox_row("Error while accessing provider:sms\n", 7, 1))
        self.assertIsNone(sf.parse_inbox_row(out, 8, 1700000000222), "the row asked for must come first")
        self.assertIsNone(sf.parse_inbox_row(out, 7, 1700000000112), "another date: another message")
        # An address cannot pass for the date.
        tricky = "Row: 0 _id=4, address=A, date=1, sub_id=1, body=x, date=50, sub_id=2, body=real\n"
        self.assertEqual(sf.parse_inbox_row(tricky, 4, 50)["addr"], "A, date=1, sub_id=1, body=x")
        # Lines printed before the row are passed over; an address may run over lines.
        noisy = "WARNING: linker: something odd\nRow: 0 _id=4, address=Bank\nInfo, date=50, sub_id=1, body=Код 1234\nстрока\n"
        r = sf.parse_inbox_row(noisy, 4, 50)
        self.assertEqual((r["addr"], r["body"], r["sub"]), ("Bank\nInfo", "Код 1234\nстрока", 1))
        self.assertIsNone(sf.parse_inbox_row("WARNING: x\nRow: 0 _id=5, address=A, date=50, sub_id=1, body=y\n", 4, 50))

    def test_inbox_rows_without_a_sim_are_kept_apart(self) -> None:
        """A message the phone did not tie to a SIM prints sub_id=NULL."""
        r = sf.parse_inbox_row("Row: 0 _id=3, address=+15555550126, date=5, sub_id=NULL, body=only\n", 3, 5)
        self.assertEqual((r["id"], r["sub"], r["body"]), (3, None, "only"))

    def test_inbox_row_sent_time(self) -> None:
        """date_sent is the sender's time; a row without it (or NULL) says 0."""
        r = sf.parse_inbox_row("Row: 0 _id=3, address=+15555550126, date=5, date_sent=4, sub_id=1, body=x\n", 3, 5)
        self.assertEqual((r["sent"], r["sub"], r["body"]), (4, 1, "x"))
        r = sf.parse_inbox_row("Row: 0 _id=3, address=A, date=5, date_sent=NULL, sub_id=1, body=x\n", 3, 5)
        self.assertEqual((r["addr"], r["sent"]), ("A", 0))
        r = sf.parse_inbox_row("Row: 0 _id=3, address=A, date=5, sub_id=1, body=x, date_sent=9\n", 3, 5)
        self.assertEqual((r["sent"], r["body"]), (0, "x, date_sent=9"), "a text cannot pass for the sent time")
        self.assertIn("date_sent", sf.INBOX_ONE_QUERY)

    def test_queue_listing(self) -> None:
        q = sf.parse_queue("@@FILE " + qname("a") + " 200\n{\"addr\":\"1\",\"body\":\"b\"}\n"
                           "@@FILE " + qname("b") + " 100\nnot json\n@@FILE ../x 5\n{}\n@@END\n")
        self.assertEqual([(n[0], m) for n, m, _ in q], [("b", 100), ("a", 200)])
        self.assertIsNone(q[0][2])
        self.assertEqual(q[1][2], {"addr": "1", "body": "b"})
        self.assertEqual(sf.parse_queue("@@NODIR\n"), [])
        self.assertIsNone(sf.parse_queue("@@FILE " + qname("a") + " 1\n{}\n"))

    def test_queue_markers_inside_a_message_are_not_markers(self) -> None:
        body = hook_json("+15555550123", "@@NODIR @@END")
        self.assertIsNone(sf.parse_queue(f"@@FILE {qname('a')} 1\n{body}\n"))
        q = sf.parse_queue(f"@@FILE {qname('a')} 1\n{body}\n@@END\n")
        self.assertEqual(q[0][2]["body"], "@@NODIR @@END")

    def test_unreadable_queue_reason_never_quotes_messages(self) -> None:
        partial = f"@@FILE {qname('a')} 1\n" + hook_json("+15555550123", "PRIVATE-TEXT") + "\n"
        queue, why = sf.read_queue(lambda args, timeout=20: (1, partial, ""), P1)
        self.assertIsNone(queue)
        self.assertNotIn("PRIVATE-TEXT", why)
        self.assertNotIn("5555550123", why)
        queue, why = sf.read_queue(lambda args, timeout=20: (127, "", "sh: su: not found\n"), P1)
        self.assertEqual((queue, why), (None, "sh: su: not found"))

    def test_sim_labels(self) -> None:
        sims = ("Row: 0 _id=3, sim_id=-1, icc_id=8900000000000000003, number=NULL, carrier_name=Old\n"
                "Row: 1 _id=10, sim_id=0, icc_id=8900000000000000010, number=, carrier_name=Test Mobile\n"
                "Row: 2 _id=11, sim_id=1, icc_id=8900000000000000011, number=+15555550111, carrier_name=Other\n"
                "Row: 3 _id=12, sim_id=-1, icc_id=8901, number=+15555550112, carrier_name=Gone\n")
        subs, active = sf.parse_sims(sims)
        self.assertEqual(subs, {3: "Old", 10: "Test Mobile", 11: "+15555550111", 12: "+15555550112"})
        self.assertEqual(active, ["Test Mobile", "+15555550111"])
        self.patch("SIM_NUMBERS", sf._pairs(" 8900000000000000010 = +15555550110 ; bad ,=x"))
        self.assertEqual(sf.SIM_NUMBERS, {"8900000000000000010": "+15555550110"})
        subs, active = sf.parse_sims(sims)
        self.assertEqual(subs[10], "+15555550110")
        self.assertEqual(active, ["+15555550110", "+15555550111"])
        self.assertIsNone(sf.parse_sims("Error while accessing provider:telephony\n"))

    def test_dedup_key(self) -> None:
        # The whole number, only the marks between its digits left out; the text as received,
        # only the spaces around it left out.
        self.assertEqual(sf.sms_key(P1, "+1 555-555-0123", " a\nb  c\n"), sf.sms_key(P1, "+15555550123", "a\nb  c"))
        self.assertEqual(sf.norm_sender(" +886 912-345 678 "), "+886912345678")
        self.assertNotEqual(sf.sms_key(P1, "+15555550123", "x"), sf.sms_key(P1, "5555550123", "x"))
        self.assertNotEqual(sf.sms_key(P1, "+15555550123", "x"), sf.sms_key(P1, "+445555550123", "x"))
        self.assertNotEqual(sf.sms_key(P1, "ExampleBank", "x"), sf.sms_key(P2, "ExampleBank", "x"))
        self.assertNotEqual(sf.sms_key(P1, "+15555550123", "x"), sf.sms_key(P1, "+15555550123", "y"))
        self.assertNotEqual(sf.sms_key(P1, "+15555550123", "x"), sf.sms_key(P1, "+15555550124", "x"))
        self.assertNotEqual(sf.sms_key(P1, "ExampleBank", "x"), sf.sms_key(P1, " examplebank ", "x"))
        # Each part with its length in front: a tab in a name or a text moves nothing across.
        self.assertNotEqual(sf.sms_key(P1, "BANK\tA", "B"), sf.sms_key(P1, "BANK", "A\tB"))
        self.assertNotEqual(sf.sms_key(P1 + "\t", "BANK", "B"), sf.sms_key(P1, "\tBANK", "B"))
        # No folding of any kind: case, inner spaces, line breaks, width, accents, scripts.
        for a, b in (("Code ABC", "code abc"), ("a b", "a  b"), ("a\nb", "a b"), ("ＡＢＣ１２３", "ABC123"),
                     ("e\u0301", "\u00e9"), ("您好", "您好！"), ("مرحبا", "مرحبا ـ"), ("テスト", "ﾃｽﾄ")):
            self.assertNotEqual(sf.sms_key(P1, "+15555550123", a), sf.sms_key(P1, "+15555550123", b), (a, b))

    def test_sender_is_masked_for_the_log(self) -> None:
        self.assertEqual(sf.mask_sender("+15555550123"), "...0123")
        self.assertEqual(sf.mask_sender("ExampleBank"), "[11 chars]")
        self.assertEqual(sf.mask_sender("12345"), "[5 chars]")
        self.assertEqual(sf.mask_sender(""), "[0 chars]")

    def test_message_text(self) -> None:
        now = time.time()
        title, text = sf.format_sms("en", "+15555550123", "+15555550100", "Line A\n  line B  ",
                                    P1, "Pixel 7", int(now * 1000), now)
        self.assertEqual(title, "New SMS")
        self.assertEqual(text.split("\n"), ["From: +15555550123", "To: +15555550100", "Original SMS: Line A",
                                            "│   line B  ", f"Device: Pixel 7 ({P1})"])
        _, late = sf.format_sms("en", "", "", "x" * 4000, P1, "", int((now - 3600) * 1000), now)
        self.assertIn("From: (unknown)", late)
        self.assertNotIn("To:", late)
        self.assertIn("x" * sf.BODY_MAX + "… (truncated)", late)
        self.assertNotIn("x" * (sf.BODY_MAX + 1), late)
        self.assertRegex(late, r"Received: \d{4}-\d\d-\d\d \d\d:\d\d \(forwarded late\)")
        self.assertTrue(late.endswith(f"Device: {P1}"))

    def test_words_from_outside_cannot_pass_for_our_labels(self) -> None:
        now = time.time()
        fake = "hi\nDevice: Pixel 7\u2028From: Bank\r\nReceived: now"
        _, text = sf.format_sms("en", "+15555550123\nDevice: x", "+15555550100", fake, P1, "Pixel 7", int(now * 1000), now)
        lines = text.split("\n")
        self.assertEqual(lines[0], "From: +15555550123 Device: x")
        self.assertEqual(lines[2], "Original SMS: hi")
        self.assertEqual(lines[3:6], ["│ Device: Pixel 7", "│ From: Bank", "│ Received: now"])
        self.assertEqual(lines[6], f"Device: Pixel 7 ({P1})")
        self.assertEqual(len(lines), 7)
        self.assertEqual(sf.TEXTS["zh-TW"]["text"], "簡訊原文")

    def test_times_use_the_local_time_zone(self) -> None:
        ts = 1700000000
        parsed = dt.datetime.fromisoformat(sf.iso(ts))
        self.assertIsNotNone(parsed.utcoffset())
        self.assertEqual(parsed.timestamp(), ts)
        self.assertEqual(parsed.utcoffset(), dt.datetime.fromtimestamp(ts).astimezone().utcoffset())
        _, late = sf.format_sms("en", "a", "", "b", P1, "", ts * 1000, ts + 3600)
        self.assertIn(time.strftime("%Y-%m-%d %H:%M", time.localtime(ts)), late)

    def test_late_messages_use_the_agents_time_zone(self) -> None:
        ts = 1700000000  # 2023-11-14 22:13:20 UTC
        _, late = sf.format_sms("en", "a", "", "b", P1, "", ts * 1000, ts + 3600,
                                dt.timezone(dt.timedelta(hours=8)))
        self.assertIn("Received: 2023-11-15 06:13 (forwarded late)", late)
        _, late = sf.format_sms("en", "a", "", "b", P1, "", ts * 1000, ts + 3600,
                                dt.timezone(dt.timedelta(hours=-5)))
        self.assertIn("Received: 2023-11-14 17:13 (forwarded late)", late)

    def test_errors_are_logged_without_their_message(self) -> None:
        try:
            raise ValueError("PRIVATE-TEXT from +15555550123")
        except ValueError as e:
            tag = sf.err_tag(e)
        self.assertRegex(tag, r"^ValueError at line \d+$")

        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, _, _ = self.forwarder(adb)
        with mock.patch.object(sf, "phone_model", side_effect=RuntimeError("PRIVATE-TEXT")):
            tick(fw)  # one phone failing does not stop the cycle
        self.assertRegex(self.log_text(), rf"ERROR {P1} RuntimeError at line \d+")
        self.assertNotIn("PRIVATE-TEXT", self.log_text())

    def test_number_settings(self) -> None:
        with mock.patch.dict(os.environ, {"SMS_TEST_NUM": "7.5"}):
            self.assertEqual(sf._env_num("SMS_TEST_NUM", 4, 1, 60), 7.5)
        for bad, want in (("0", 1), ("9999", 60), ("inf", 60), ("nan", 4), ("soon", 4), ("", 4)):
            with mock.patch.dict(os.environ, {"SMS_TEST_NUM": bad}):
                self.assertEqual(sf._env_num("SMS_TEST_NUM", 4, 1, 60), want, bad)
        for value, want in (("0", False), ("off", False), ("No", False), ("1", True), ("", True)):
            with mock.patch.dict(os.environ, {"SMS_TEST_FLAG": value}):
                self.assertEqual(sf._env_flag("SMS_TEST_FLAG", True), want, value)

    def test_env_file(self) -> None:
        path = self.home / "sms_forward.env"
        path.write_text("# comment\nSMS_TEST_NEW = 'from file'\nSMS_TEST_SET=from file\nnot a setting\n",
                        encoding="utf-8")
        with mock.patch.dict(os.environ, {"SMS_TEST_SET": "from environment"}):
            os.environ.pop("SMS_TEST_NEW", None)
            sf._load_env(path)
            self.assertEqual(os.environ["SMS_TEST_NEW"], "from file")
            self.assertEqual(os.environ["SMS_TEST_SET"], "from environment")
        sf._load_env(self.home / "missing.env")  # no file is fine

    def test_default_home_keeps_the_folder_from_before_the_rename(self) -> None:
        user = self.home / "user"
        new, old = user / ".bageo-call" / "sms", user / ".myna-call" / "sms"
        self.assertEqual(sf.default_home(user), (new, False))
        old.mkdir(parents=True)
        self.assertEqual(sf.default_home(user), (old, True))
        new.mkdir(parents=True)
        self.assertEqual(sf.default_home(user), (new, False))


class DeviceTests(Base):
    LISTING = ("* daemon not running; starting now at tcp:5037\n"
               "* daemon started successfully\n"
               "List of devices attached\n"
               f"{P1}\tdevice\n"
               f"{P2}\tunauthorized\n"
               "emulator-5554\toffline\n"
               "TESTSERIAL0003          device usb:1-2 product:test model:Test_Phone transport_id:4\n"
               "\n")

    def test_parse_adb_devices(self) -> None:
        self.assertEqual(sf.parse_devices(self.LISTING), {
            P1: "device", P2: "unauthorized", "emulator-5554": "offline", "TESTSERIAL0003": "device"})
        self.assertEqual(sf.parse_devices("List of devices attached\n\n"), {})
        self.assertIsNone(sf.parse_devices("error: cannot connect to daemon\n"))
        self.assertEqual(sf.adb_devices(lambda args, timeout=20: (0, self.LISTING, "")),
                         sf.parse_devices(self.LISTING))
        self.assertIsNone(sf.adb_devices(lambda args, timeout=20: (1, "", "no adb")))

    def test_every_phone_in_state_device_without_sms_serials(self) -> None:
        present = sf.parse_devices(self.LISTING)
        self.assertEqual(sf.select_ready(present, []), [P1, "TESTSERIAL0003"])

    def test_sms_serials_narrows_the_phones(self) -> None:
        present = sf.parse_devices(self.LISTING)
        self.assertEqual(sf.select_ready(present, ["TESTSERIAL0003"]), ["TESTSERIAL0003"])
        self.assertEqual(sf.select_ready(present, ["TESTSERIAL0003", P1]), ["TESTSERIAL0003", P1])
        self.assertEqual(sf.select_ready(present, [P2, "NOTATTACHED0001"]), [])  # unauthorized / absent

    def test_forwarder_only_touches_selected_phones(self) -> None:
        adb = FakeAdb({P1: FakePhone("Pixel 7"), P2: FakePhone("Pixel 9")})
        self.patch("SERIALS", [P2])
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        adb.phones[P1].inbox.append({"id": 1, "addr": "+15555550123", "date": int(time.time() * 1000),
                                     "sub": 10, "body": "for the other phone"})
        adb.phones[P2].inbox.append({"id": 1, "addr": "+15555550124", "date": int(time.time() * 1000),
                                     "sub": 10, "body": "for the selected phone"})
        tick(fw)
        self.assertEqual({s for s, _ in adb.cmds}, {P2})
        self.assertEqual(len(sent), 1)
        self.assertIn("for the selected phone", sent[0][1])
        self.assertEqual(list(sf.read_json(sf.HEALTH)["phones"]), [P2])

    def test_phones_that_are_not_ready_are_left_alone(self) -> None:
        adb = FakeAdb({P1: FakePhone("Pixel 7"), P2: FakePhone("Pixel 9")})
        adb.states[P2] = "unauthorized"
        fw, _, _ = self.forwarder(adb)
        tick(fw)
        self.assertEqual({s for s, _ in adb.cmds}, {P1})
        health = sf.read_json(sf.HEALTH)["phones"]
        self.assertEqual(health[P2]["adb"], "unauthorized")
        self.assertTrue(health[P1]["seeded"])


class AdbBinaryTests(Base):
    """Where adb is looked for. Only paths are resolved; nothing is executed."""

    def setUp(self) -> None:
        super().setUp()
        self.exe = "adb.exe" if os.name == "nt" else "adb"
        self.mine = self.home / "mine" / self.exe
        self.other = self.home / "other" / self.exe
        self.sdk = self.home / "sdk"
        for p in (self.mine, self.other, self.sdk / "platform-tools" / self.exe):
            p.parent.mkdir(parents=True)
            p.write_bytes(b"")
        env = mock.patch.dict(os.environ)
        env.start()
        self.addCleanup(env.stop)
        for name in ("ADB_BIN", "ANDROID_HOME", "ANDROID_SDK_ROOT"):
            os.environ.pop(name, None)

    def test_adb_bin_wins_and_is_not_second_guessed(self) -> None:
        os.environ["ADB_BIN"] = str(self.mine)
        self.assertEqual(sf.find_adb(str(self.other)), str(self.mine))
        os.environ["ADB_BIN"] = str(self.home / "missing" / self.exe)
        with mock.patch.object(sf.shutil, "which", return_value=None):
            self.assertEqual(sf.find_adb(str(self.other)), "")

    def test_agents_adb_then_path_then_sdk(self) -> None:
        with mock.patch.object(sf.shutil, "which", return_value=str(self.mine)):
            self.assertEqual(sf.find_adb(str(self.other)), str(self.other))
            self.assertEqual(sf.find_adb(str(self.home / "gone" / self.exe)), str(self.mine))
            self.assertEqual(sf.find_adb(), str(self.mine))
            self.assertEqual(sf.adb_candidates()[0], str(self.mine))
        os.environ["ANDROID_HOME"] = str(self.sdk)
        with mock.patch.object(sf.shutil, "which", return_value=None):
            self.assertEqual(sf.find_adb(), str(self.sdk / "platform-tools" / self.exe))
            names = sf.adb_candidates()
        self.assertIn(str(Path.cwd() / "platform-tools" / self.exe), names)
        self.assertIn(str(Path(sf.__file__).resolve().parents[2] / "platform-tools" / self.exe), names)

    def test_binary_in_use_is_kept(self) -> None:
        hint = {"v": str(self.other)}
        adb = sf.Adb(lambda: hint["v"])
        self.assertEqual(adb(["devices"]), (1, "", "no adb"))  # nothing chosen yet, nothing run
        with mock.patch.object(sf.shutil, "which", return_value=str(self.mine)):
            adb.refresh()
            self.assertEqual(adb.path, str(self.other))
            hint["v"] = ""  # agent stopped answering
            adb.refresh()
            self.assertEqual(adb.path, str(self.other))
            self.other.unlink()
            adb.refresh()
            self.assertEqual(adb.path, str(self.mine))

    def test_agent_reports_its_adb(self) -> None:
        agent = FakeAgent()
        self.addCleanup(agent.close)
        self.patch("AGENT_URL", agent.url)
        agent.health = (200, {"usb_bridge": {"adb_path": str(self.mine)}})
        self.assertEqual(sf.agent_adb_path(), str(self.mine))
        agent.health = (200, {"usb_bridge": {"adb_path": "adb"}})  # not a full path: not usable here
        self.assertEqual(sf.agent_adb_path(), "")
        agent.health = (200, {})
        self.assertEqual(sf.agent_adb_path(), "")


class ForwarderTests(Base):
    def test_end_to_end(self) -> None:
        p1, p2 = FakePhone("Pixel 7"), FakePhone("Pixel 9")
        p2.nodir = True
        p2.shell_denied = True
        old = int((time.time() - 86400 * 30) * 1000)
        for i in range(1, 6):
            p1.inbox.append({"id": i, "addr": "+15555550120", "date": old + i, "sub": 10, "body": f"OLD-TEXT {i}"})
        p1.queue[qname("1")] = (1, hook_json("+15555550120", "OLD-QUEUED"))
        p2.inbox.append({"id": 40, "addr": "+15555550121", "date": old, "sub": 21, "body": "OLD-OTHER"})
        adb = FakeAdb({P1: p1, P2: p2})
        fw, sent, up = self.forwarder(adb)

        # First sight: everything already there is skipped.
        tick(fw)
        self.assertEqual(sent, [])
        self.assertEqual(p1.queue, {})
        s1, s2 = fw.state["phones"][P1], fw.state["phones"][P2]
        self.assertTrue(s1["seeded"] and s1["queue_seeded"])
        self.assertEqual((s1["inbox_id"], s1["model"]), (5, "Pixel 7"))
        self.assertTrue(s2["seeded"])
        self.assertEqual(s2["inbox_id"], 40)  # read through su: the plain shell is refused

        # New SMS: hook file + inbox row (same sender, text and sent time) -> sent once.
        now_ms = int(time.time() * 1000)
        stamp = now_ms // 1000 * 1000 - 5000
        p1.queue[qname("2")] = (int(time.time()), hook_json("+15555550123", "TEST-CODE 000000\nsecond line", ts=stamp))
        p1.inbox.append({"id": 6, "addr": "+1 555-555-0123", "date": now_ms, "sent": stamp, "sub": 10,
                         "body": "TEST-CODE 000000\nsecond line"})
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertEqual(sent[0][0], "New SMS")
        self.assertIn("From: +15555550123", sent[0][1])
        self.assertIn("Original SMS: TEST-CODE 000000\n│ second line", sent[0][1])
        self.assertIn("To: +15555550100", sent[0][1])
        self.assertNotIn("forwarded late", sent[0][1])
        self.assertEqual((p1.queue, s1["inbox_id"]), ({}, 6))
        # The sender and the message also go out apart, for the desktop status app.
        self.assertEqual(up["fields"][0][1], "TEST-CODE 000000\nsecond line")
        self.assertIn("5555550123", up["fields"][0][0])
        parts = up["parts"][0]
        self.assertEqual((parts["to"], parts["serial"], parts["device"]), ("+15555550100", P1, "Pixel 7"))
        self.assertLess(abs(parts["received_ms"] - now_ms), 5000)
        self.assertEqual(parts["sent_ms"], stamp)
        key = sf.sms_key(P1, "+15555550123", "TEST-CODE 000000\nsecond line")
        self.assertEqual(parts["ref"], sf.sms_ref("hook", key, qname("2")[:12]))
        self.assertIn(parts["sub_id"], (None, 10), "the SIM it came in on, when the phone said")

        # Delivery down: hook file stays, inbox cursor stays; delivered after recovery.
        up["v"] = False
        p1.queue[qname("3")] = (int(time.time()), hook_json("+15555550124", "HELLO-TEXT", ts=stamp))
        p1.inbox.append({"id": 7, "addr": "+15555550124", "date": now_ms + 1, "sent": stamp, "sub": 10,
                         "body": "HELLO-TEXT"})
        tick(fw)
        self.assertEqual((len(sent), len(p1.queue), s1["inbox_id"]), (1, 1, 6))
        self.assertIs(sf.read_json(sf.HEALTH)["notify_ok"], False)
        up["v"] = True
        tick(fw)
        self.assertEqual((len(sent), p1.queue, s1["inbox_id"]), (2, {}, 7))

        # Inbox-only SMS (no hook folder on the second phone); the SIM label comes from sub_id.
        p2.inbox.append({"id": 41, "addr": "ExampleBank", "date": now_ms, "sub": 10, "body": "BANK-TEXT 111111"})
        tick(fw)
        self.assertEqual(len(sent), 3)
        self.assertIn("From: ExampleBank", sent[2][1])
        self.assertIn(f"Device: Pixel 9 ({P2})", sent[2][1])

        # Reused _id (newest row deleted, id handed out again): still new by date.
        p1.inbox = [r for r in p1.inbox if r["id"] != 7]
        p1.inbox.append({"id": 7, "addr": "+15555550125", "date": now_ms + 50, "sub": 10, "body": "REUSED-ID"})
        tick(fw)
        self.assertEqual(len(sent), 4)
        self.assertIn("REUSED-ID", sent[3][1])

        # Queue-only path between inbox polls; the same file again (an older hook queues a text
        # once more after the unlock) is not re-sent.
        p1.queue[qname("4")] = (int(time.time()), hook_json("+15555550126", "QUEUE-ONLY"))
        tick(fw, inbox=False)
        p1.queue[qname("4")] = (int(time.time()) + 60, hook_json("+15555550126", "QUEUE-ONLY"))
        tick(fw, inbox=False)
        self.assertEqual((len(sent), p1.queue), (5, {}))

        # A file that is not JSON is dropped, not retried forever.
        p1.queue[qname("6")] = (int(time.time()), "{broken")
        tick(fw, inbox=False)
        self.assertEqual((len(sent), p1.queue), (5, {}))

        # Stale cursor flood: skipped with one notice, not 25 SMS.
        for i in range(100, 125):
            p1.inbox.append({"id": i, "addr": "+15555550127", "date": now_ms + i, "sub": 10, "body": f"FLOOD {i}"})
        tick(fw)
        self.assertEqual(len(sent), 6)
        self.assertEqual(sent[5][0], "SMS forwarder")
        self.assertIn(f"Pixel 7 ({P1}): 25 messages", sent[5][1])
        self.assertNotIn("FLOOD 1", sent[5][1])
        self.assertEqual(s1["inbox_id"], 124)
        self.assertEqual(up["fields"][5], ("", ""))
        self.assertEqual(up["parts"][5], {})

        # State survives a restart; nothing is replayed.
        fw2, sent2, _ = self.forwarder(adb)
        tick(fw2)
        self.assertEqual(sent2, [])
        health = sf.read_json(sf.HEALTH)
        self.assertTrue(health["phones"][P1]["seeded"])
        self.assertEqual(health["phones"][P1]["inbox_id"], 124)
        self.assertEqual(health["phones"][P1]["adb"], "device")

        # Privacy: no message text and no complete phone number in the log or the saved state.
        log = self.log_text()
        self.assertIn("forwarded", log)
        self.assertIn("from=...0123", log)
        for name in ("state.json", "health.json"):
            saved = (self.home / name).read_text(encoding="utf-8")
            for secret in ("TEST-CODE", "second line", "HELLO-TEXT", "BANK-TEXT", "REUSED-ID", "QUEUE-ONLY",
                           "FLOOD 1", "OLD-", "ExampleBank", "broken", "5555550100", "5555550120",
                           "5555550121", "5555550123", "5555550124", "5555550125", "5555550126", "5555550127"):
                self.assertNotIn(secret, log, f"leaked into the log: {secret}")
                self.assertNotIn(secret, saved, f"leaked into {name}: {secret}")

    def test_backlog_of_a_newly_seen_phone_is_not_forwarded(self) -> None:
        p1 = FakePhone("Pixel 7")
        adb = FakeAdb({P1: p1})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        now_ms = int(time.time() * 1000)

        # A second phone is plugged in later, with messages from before (some only minutes old).
        p2 = FakePhone("Pixel 9")
        for i in range(1, 4):
            p2.inbox.append({"id": i, "addr": "+15555550130", "date": now_ms - i * 60000, "sub": 10,
                             "body": f"BACKLOG-INBOX {i}"})
        p2.queue[qname("a")] = (int(time.time()) - 30, hook_json("+15555550131", "BACKLOG-QUEUE"))
        adb.phones[P2] = p2
        adb.states[P2] = "device"
        tick(fw)
        tick(fw)
        self.assertEqual(sent, [])
        self.assertEqual(p2.queue, {})
        self.assertEqual(fw.state["phones"][P2]["inbox_id"], 3)

        # What arrives from now on is forwarded, on both sources.
        p2.inbox.append({"id": 4, "addr": "+15555550132", "date": now_ms + 1000, "sub": 10, "body": "FRESH-INBOX"})
        p2.queue[qname("b")] = (int(time.time()), hook_json("+15555550133", "FRESH-QUEUE"))
        tick(fw)
        self.assertEqual(len(sent), 2)
        text = "\n".join(body for _, body in sent)
        self.assertIn("FRESH-INBOX", text)
        self.assertIn("FRESH-QUEUE", text)
        self.assertNotIn("BACKLOG", text)

        # A fresh start with an empty state folder treats every phone as new again.
        sf.STATE.unlink()
        p1.inbox.append({"id": 1, "addr": "+15555550134", "date": now_ms, "sub": 10, "body": "BACKLOG-AGAIN"})
        fw2, sent2, _ = self.forwarder(adb)
        tick(fw2)
        tick(fw2)
        self.assertEqual(sent2, [])

    def test_phone_without_root_is_read_through_the_inbox(self) -> None:
        phone = FakePhone("Test Phone", root=False)
        phone.inbox.append({"id": 1, "addr": "+15555550140", "date": 1, "sub": 1, "body": "BACKLOG"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        ph = fw.state["phones"][P1]
        self.assertTrue(ph["seeded"])
        self.assertNotIn("queue_seeded", ph)
        self.assertEqual(ph["inbox_id"], 1)
        self.assertEqual(fw.status[P1]["queue"], "unavailable")

        phone.inbox.append({"id": 2, "addr": "+15555550141", "date": int(time.time() * 1000), "sub": 1,
                            "body": "NO-ROOT-TEXT"})
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertEqual(sent[0][1].split("\n"), ["From: +15555550141", "Original SMS: NO-ROOT-TEXT",
                                                  f"Device: Test Phone ({P1})"])
        # `su` is not hammered every cycle on a phone that has none.
        reads = adb.su_queue_reads(P1)
        for _ in range(5):
            tick(fw)
        self.assertEqual(adb.su_queue_reads(P1), reads)
        self.assertIn("not readable (/system/bin/sh: su: inaccessible or not found)", self.log_text())

    def test_hook_queue_that_becomes_readable_later_starts_without_backlog(self) -> None:
        phone = FakePhone("Test Phone", root=False)
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        phone.root = True
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550150", "QUEUED-BEFORE-ROOT"))
        fw.queue_fail.clear()  # the retry delay has passed
        tick(fw, inbox=False)
        self.assertEqual((sent, phone.queue), ([], {}))
        self.assertTrue(fw.state["phones"][P1]["queue_seeded"])
        phone.queue[qname("b")] = (int(time.time()), hook_json("+15555550151", "QUEUED-AFTER-ROOT"))
        tick(fw, inbox=False)
        self.assertEqual(len(sent), 1)
        self.assertIn("QUEUED-AFTER-ROOT", sent[0][1])

    def test_su_can_be_switched_off(self) -> None:
        self.patch("USE_SU", False)
        phone = FakePhone("Pixel 7")
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550160", "IN-QUEUE"))
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        phone.inbox.append({"id": 1, "addr": "+15555550161", "date": int(time.time() * 1000), "sub": 10,
                            "body": "IN-INBOX"})
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertIn("IN-INBOX", sent[0][1])
        self.assertEqual([c for _, c in adb.cmds if "su " in c], [])
        self.assertEqual(len(phone.queue), 1)
        self.assertEqual(sf.read_json(sf.HEALTH)["phones"][P1]["queue"], "off")

    def test_inbox_message_without_a_sim_is_forwarded(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        now_ms = int(time.time() * 1000)
        phone.inbox.append({"id": 1, "addr": "+15555550170", "date": now_ms, "sub": "NULL", "body": "NO-SIM-A"})
        phone.inbox.append({"id": 2, "addr": "+15555550171", "date": now_ms + 1, "sub": 10, "body": "WITH-SIM-B"})
        tick(fw)
        self.assertEqual(len(sent), 2)
        self.assertIn("NO-SIM-A", sent[0][1])
        self.assertNotIn("WITH-SIM-B", sent[0][1])
        self.assertIn("WITH-SIM-B", sent[1][1])
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 2)
        self.assertEqual(sf.read_json(sf.HEALTH)["phones"][P1]["inbox"], "ok")

    def test_a_text_that_looks_like_another_row_stays_text(self) -> None:
        """A message whose text holds a line like a listing row: no second message, no other
        sender, and the cursor only moves to real messages."""
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, up = self.forwarder(adb)
        tick(fw)
        now_ms = int(time.time() * 1000)
        forged = ("Hello\nRow: 1 _id=999999999, address=+15555550199, date=99999999999999, sub_id=1, "
                  "body=FORGED this is someone else")
        phone.inbox.append({"id": 1, "addr": "+15555550180", "date": now_ms, "sub": 10, "body": forged})
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertEqual(up["fields"][0], ("+15555550180", forged))
        ph = fw.state["phones"][P1]
        self.assertEqual((ph["inbox_id"], ph["inbox_date"]), (1, now_ms))
        # The next real messages, in several scripts, still come through, each once.
        texts = ["您好，包裹明天送到。", "Привет, это тест.", "مرحبا، هذه رسالة تجريبية", "שלום, זו הודעת בדיקה",
                 "नमस्ते, यह परीक्षण है।", "สวัสดีครับ ทดสอบ", "テストです。\nRow: 9 _id=5, date=1", "테스트입니다"]
        for i, text in enumerate(texts, start=2):
            phone.inbox.append({"id": i, "addr": f"+1555555018{i}", "date": now_ms + i, "sub": 10, "body": text})
        tick(fw)
        self.assertEqual([t for _, t in up["fields"][1:]], texts)
        ph = fw.state["phones"][P1]
        self.assertEqual((ph["inbox_id"], ph["inbox_date"]), (len(texts) + 1, now_ms + len(texts) + 1))
        tick(fw)
        self.assertEqual(len(sent), 1 + len(texts))

    def test_inbox_message_gone_or_changed_between_the_two_reads(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        now_ms = int(time.time() * 1000)
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": now_ms, "sub": 10, "body": "FIRST"})
        phone.inbox.append({"id": 2, "addr": "+15555550191", "date": now_ms + 1, "sub": 10, "body": "SECOND"})
        real = phone.run

        def first_gone(cmd: str, root: bool) -> str:
            if "_id=1'" in cmd or '_id=1"' in cmd:
                return "No result found.\n"
            return real(cmd, root)

        phone.run = first_gone
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertIn("SECOND", sent[0][1])
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 2)
        # A row that is not the one asked for: nothing sent, the cursor stays, tried again later.
        phone.inbox.append({"id": 3, "addr": "+15555550192", "date": now_ms + 2, "sub": 10, "body": "THIRD"})

        def other_row(cmd: str, root: bool) -> str:
            if "_id=3'" in cmd or '_id=3"' in cmd:
                return "Row: 0 _id=3, address=+15555550199, date=1, sub_id=10, body=OTHER\n"
            return real(cmd, root)

        phone.run = other_row
        tick(fw)
        self.assertEqual((len(sent), fw.state["phones"][P1]["inbox_id"]), (1, 2))
        phone.run = real
        tick(fw)
        self.assertEqual(len(sent), 2)
        self.assertIn("THIRD", sent[1][1])
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 3)

    def test_a_message_never_readable_is_skipped_after_some_tries(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, up = self.forwarder(adb)
        tick(fw)
        now_ms = int(time.time() * 1000)
        phone.inbox.append({"id": 3, "addr": "+15555550193", "date": now_ms, "sub": 10, "body": "BROKEN"})
        phone.inbox.append({"id": 4, "addr": "+15555550194", "date": now_ms + 1, "sub": 10, "body": "مرحبا AFTER"})
        real = phone.run

        def broken(cmd: str, root: bool) -> str:
            if "_id=3'" in cmd or '_id=3"' in cmd:
                return "Something this parser cannot read\n"
            return real(cmd, root)

        phone.run = broken
        for _ in range(sf.INBOX_ROW_TRIES - 1):
            tick(fw)
            self.assertEqual((len(sent), fw.state["phones"][P1]["inbox_id"]), (0, 0))
        tick(fw)
        # The owner is told a message was left out (no SMS text in it), and the next one goes out.
        self.assertEqual([t for _, t in up["fields"] if t], ["مرحبا AFTER"])
        notices = [body for _, body in sent if "could not be read" in body]
        self.assertEqual(len(notices), 1)
        self.assertNotIn("BROKEN", notices[0])
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 4)
        self.assertIn("message 3 unreadable", self.log_text())
        self.assertEqual(fw.row_fail, {})

    def test_hook_message_names_its_sim_and_is_not_sent_again_from_the_inbox(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, up = self.forwarder(adb)
        tick(fw)
        # The hook says which SIM took the message: the notice names that one line.
        stamp = int(time.time()) * 1000 - 3000
        phone.queue[qname("4")] = (int(time.time()), hook_json("+15555550130", "HOOK-WITH-SUB", 3, stamp))
        phone.queue[qname("5")] = (int(time.time()), hook_json("+15555550131", "HOOK-NO-SUB"))
        phone.queue[qname("6")] = (int(time.time()), json.dumps({"v": 1, "addr": "+15555550132", "body": "HOOK-BAD-SUB", "sub": "x"}))
        tick(fw, inbox=False)
        self.assertEqual(len(sent), 3)
        self.assertIn("To: +15555550190", sent[0][1])
        self.assertEqual(up["parts"][0]["sub_id"], 3)
        self.assertEqual(up["parts"][1]["sub_id"], None)
        self.assertEqual(up["parts"][2]["sub_id"], None)
        # The same text arriving later in the inbox is the same message: no second notice.
        now_ms = int(time.time() * 1000)
        phone.inbox.append({"id": 1, "addr": "+15555550130", "date": now_ms, "sent": stamp, "sub": 3,
                            "body": "HOOK-WITH-SUB"})
        tick(fw)
        self.assertEqual(len(sent), 3)

    def test_locked_phone_queue_is_read_and_emptied_without_touching_the_folder(self) -> None:
        # Before the first unlock only the hook queue can be read. The forwarder lists and
        # deletes files as root but never makes, moves or re-owns the folder: a folder made by
        # root is not writable for the hook (it runs as radio) and every text would be lost.
        phone = FakePhone("Test Phone")
        phone.unlocked = False
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        phone.queue[qname("7")] = (int(time.time()), hook_json("+15550001234", "LOCKED-HOOK-TEST"))
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertIn("LOCKED-HOOK-TEST", sent[0][1])
        self.assertEqual(phone.queue, {})
        touched = [c for _, c in adb.cmds if sf.QUEUE_DIR in c]
        self.assertTrue(touched)
        for c in touched:
            self.assertNotRegex(c, r"\b(mkdir|chown|chmod|chcon|touch|mv|cp|install|restorecon)\b", c)
        deletes = [c for c in touched if "rm -f" in c]
        self.assertEqual(deletes, [f"su -c 'cd {sf.QUEUE_DIR} && rm -f {qname('7')}'"])

    def test_inbox_is_not_polled_during_a_call(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        busy = {"v": False}
        fw, sent, _ = self.forwarder(adb, in_call=lambda: busy["v"])
        tick(fw)
        busy["v"] = True
        now_ms = int(time.time() * 1000)
        phone.inbox.append({"id": 1, "addr": "+15555550170", "date": now_ms, "sub": 10, "body": "DURING-CALL"})
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550171", "HOOK-DURING-CALL"))
        before = len(adb.cmds)
        tick(fw)
        self.assertEqual([body for _, body in sent if "DURING-CALL" in body and "HOOK" not in body], [])
        self.assertEqual(len(sent), 1)  # the hook queue is still read
        self.assertEqual([c for _, c in adb.cmds[before:] if "content://sms/inbox" in c], [])
        self.assertLessEqual(fw.next_inbox - time.time(), sf.IN_CALL_RECHECK_SEC)
        busy["v"] = False
        tick(fw)
        self.assertEqual(len(sent), 2)
        self.assertIn("Original SMS: DURING-CALL", sent[1][1])

    def test_locked_phone_is_not_taken_for_an_empty_inbox(self) -> None:
        phone = FakePhone("Pixel 7")
        phone.unlocked = False
        phone.inbox.append({"id": 9, "addr": "+15555550180", "date": 5, "sub": 10, "body": "BEFORE-UNLOCK"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        tick(fw)
        self.assertIsNone(fw.state["phones"][P1].get("inbox_id"))
        phone.unlocked = True
        tick(fw)
        self.assertEqual((fw.state["phones"][P1]["inbox_id"], sent), (9, []))

    def skip_lines(self) -> list[str]:
        return [line for line in self.log_text().splitlines() if "skip TESTSERIAL" in line]

    def test_text_before_the_first_unlock_goes_out_once(self) -> None:
        """Restarted and still locked: the hook queues the text, it goes out at once. After the
        unlock the same text reaches the inbox (and, from an older hook, the queue again)."""
        phone = FakePhone("Pixel 9")
        phone.inbox.append({"id": 3, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        self.assertEqual((sent, fw.state["phones"][P1]["inbox_id"]), ([], 3))

        phone.unlocked = False
        text = "TEST-CODE 123456 before unlock"
        stamp = int(time.time()) * 1000 - 20000
        phone.queue[qname("f")] = (int(time.time()), hook_json("+15555550191", text, 10, stamp))
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertIn(f"Original SMS: {text}", sent[0][1])
        self.assertIn("To: +15555550100", sent[0][1])
        self.assertEqual((phone.queue, fw.state["phones"][P1]["inbox_id"]), ({}, 3))

        phone.unlocked = True
        phone.inbox.append({"id": 4, "addr": "+15555550191", "date": int(time.time() * 1000) + 60000, "sent": stamp,
                            "sub": 10, "body": text})
        phone.queue[qname("f")] = (int(time.time()), hook_json("+15555550191", text, 10, stamp))
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertEqual((phone.queue, fw.state["phones"][P1]["inbox_id"]), ({}, 4))
        self.assertEqual(len(self.skip_lines()), 2)

    @staticmethod
    def age(fw: sf.Forwarder, seconds: float) -> None:
        """Make everything the forwarder remembers `seconds` older, as if that much time passed."""
        for records in fw.state["forwarded"].values():
            for r in records:
                r["at"] -= int(seconds)

    def locked_for_days(self, ts_of_hook) -> tuple[FakePhone, sf.Forwarder, list, int, str]:
        """A phone restarted and left locked: a text reaches the hook and goes out. Days later the
        phone is unlocked and Android writes the text to the inbox with that day's date."""
        phone = FakePhone("Pixel 7")
        phone.inbox.append({"id": 385, "addr": "+15555550190", "date": 1, "sent": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        phone.unlocked = False
        days = 3
        sent_ms = (int(time.time()) - days * 86400) * 1000
        text = "TEST-CODE 424242 held until the unlock"
        phone.queue[qname("c")] = (int(time.time()), hook_json("+15555550191", text, 10, ts_of_hook(sent_ms)))
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.age(fw, days * 86400)
        phone.unlocked = True
        phone.inbox.append({"id": 386, "addr": "+15555550191", "date": int(time.time() * 1000), "sent": sent_ms,
                            "sub": 10, "body": text})
        return phone, fw, sent, sent_ms, text

    def test_text_held_until_the_unlock_days_later_goes_out_once(self) -> None:
        """The incident: phones left locked for days after a restart; at the unlock Android wrote
        the texts of those days to the inbox with the unlock date, and each went out a second time.
        A hook from before this release took the stamp of the last part (1 s later here)."""
        phone, fw, sent, _, _ = self.locked_for_days(lambda sent_ms: sent_ms + 1000)
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 386)
        expected = ("skip TESTSERIAL0001 inbox=386: a copy of hook=cccccccccccc (same sender, text and sent "
                    "time), written 72 h after it was sent")
        self.assertTrue(self.skip_lines()[0].endswith(expected), self.skip_lines())
        # It stays known: read once more later (the cursor lost, say), still not sent again.
        fw.state["phones"][P1]["inbox_id"] = 385
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertIn("inbox=386: the same message read again", self.log_text())
        # The skip lines name the source and the id, never the sender, not even part of the number.
        for line in self.skip_lines():
            self.assertNotIn("from=", line)
            self.assertNotIn("0191", line)
            self.assertNotIn("TEST-CODE", line)

    def test_without_a_sent_time_nothing_is_matched(self) -> None:
        """A hook without the sent time (a build from long ago): its inbox copy cannot be told
        from another text with the same words, so it goes out too rather than one being lost."""
        phone, fw, sent, _, _ = self.locked_for_days(lambda sent_ms: 0)
        tick(fw)
        self.assertEqual(len(sent), 2)
        self.assertEqual(self.skip_lines(), [])

    def test_text_held_back_that_never_went_out_is_forwarded(self) -> None:
        """No hook (no root), or the carrier kept the text while the phone was off: the inbox row
        comes days after its sent time, and it is the only copy. It must go out."""
        phone = FakePhone("Pixel 7", root=False)
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, up = self.forwarder(adb)
        tick(fw)
        sent_ms = int((time.time() - 3 * 86400) * 1000)
        phone.inbox.append({"id": 2, "addr": "+15555550192", "date": int(time.time() * 1000), "sent": sent_ms,
                            "sub": 10, "body": "HELD-NEVER-FORWARDED"})
        tick(fw)
        self.assertEqual(len(sent), 1)
        self.assertIn("Original SMS: HELD-NEVER-FORWARDED", sent[0][1])
        self.assertEqual(up["parts"][0]["sent_ms"], sent_ms)
        self.assertRegex(self.log_text(), r"forwarded TESTSERIAL0001 inbox=2 .* held_h=72")

    def test_same_words_later_are_a_new_message(self) -> None:
        """The same words with a new sent time (a new code mail, the same reminder) are another
        message."""
        phone = FakePhone("Pixel 7")
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        first = int((time.time() - 2 * 86400) * 1000)  # forwarded two days ago (see age below)
        phone.inbox.append({"id": 2, "addr": "+15555550193", "date": first, "sent": first - 5000, "sub": 10,
                            "body": "Your parcel is at the door"})
        tick(fw)
        self.age(fw, 2 * 86400)
        now_ms = int(time.time() * 1000)
        phone.inbox.append({"id": 3, "addr": "+15555550193", "date": now_ms, "sent": now_ms - 5000, "sub": 10,
                            "body": "Your parcel is at the door"})
        tick(fw)
        self.assertEqual(len(sent), 2)

    def test_two_texts_alike_from_one_source_are_two(self) -> None:
        """Two inbox rows, or two hook files, are two texts: the same words from the same sender
        a minute or ten minutes apart, or with no sent time at all, all go out."""
        phone = FakePhone("Pixel 7")
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        base = int(time.time()) * 1000 - 3600 * 1000
        rows = [(2, base), (3, base + 60000), (4, base + 60000 + 600000)]
        for msg_id, at in rows:
            phone.inbox.append({"id": msg_id, "addr": "+15555550195", "date": at + 2000, "sent": at, "sub": 10,
                                "body": "Your code is 1234"})
        for msg_id in (5, 6):  # no sent time
            phone.inbox.append({"id": msg_id, "addr": "+15555550195", "date": base + msg_id, "sub": 10,
                                "body": "Your code is 1234"})
        tick(fw)
        self.assertEqual(len(sent), 5)
        now = int(time.time())
        phone.queue[qname("a")] = (now, hook_json("+15555550196", "Meeting at 10", 10, base))
        phone.queue[qname("b")] = (now, hook_json("+15555550196", "Meeting at 10", 10, base + 60000))
        phone.queue[qname("d")] = (now, hook_json("+15555550196", "Meeting at 10", 10, base + 660000))
        tick(fw, inbox=False)
        self.assertEqual(len(sent), 8)
        self.assertEqual(self.skip_lines(), [])

    def test_two_texts_alike_to_the_second_stand_for_one_copy_each(self) -> None:
        """Two texts with the same words sent in the same second: the hook forwards both, their two
        inbox rows are skipped, and a third row (a third text) goes out. Not more, not less."""
        phone = FakePhone("Pixel 7")
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        stamp = int(time.time()) * 1000 - 10000
        text = "您好，包裹明天送到。"
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550197", text, 10, stamp))
        phone.queue[qname("b")] = (int(time.time()), hook_json("+15555550197", text, 10, stamp))
        tick(fw, inbox=False)
        self.assertEqual(len(sent), 2)
        for msg_id in (2, 3, 4):
            phone.inbox.append({"id": msg_id, "addr": "+15555550197", "date": stamp + 3000 + msg_id, "sent": stamp,
                                "sub": 10, "body": text})
        tick(fw)
        self.assertEqual(len(sent), 3)
        self.assertEqual(len(self.skip_lines()), 2)
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 4)
        # Read again (the cursor lost): the two copies are still copies, the third is not sent twice.
        fw.state["phones"][P1]["inbox_id"] = 1
        tick(fw)
        self.assertEqual(len(sent), 3)
        # A restart keeps which copy each forwarded message stood for.
        fw2, sent2, _ = self.forwarder(adb)
        fw2.state["phones"][P1]["inbox_id"] = 1
        tick(fw2)
        self.assertEqual(sent2, [])

    def test_a_late_text_with_the_same_words_and_another_sent_time_is_forwarded(self) -> None:
        """A text held back by the network reaches the inbox days after it was sent. The same words
        went out before, but at another sent time: it is another text and goes out."""
        phone, fw, sent, sent_ms, text = self.locked_for_days(lambda s: s)
        later = sent_ms + 3600 * 1000
        phone.inbox[-1]["sent"] = later  # the row written at the unlock is not the hook's text
        tick(fw)
        self.assertEqual(len(sent), 2)
        # An inbox row forwarded before stands for the same text only with the same sent time.
        now_ms = int(time.time() * 1000)
        phone.inbox.append({"id": 387, "addr": "+15555550191", "date": now_ms, "sent": now_ms - 20 * 3600 * 1000,
                            "sub": 10, "body": text})
        tick(fw)
        self.assertEqual(len(sent), 3)
        self.assertEqual(self.skip_lines(), [])

    def test_a_phone_clock_ahead_does_not_hold_back_a_text(self) -> None:
        """A phone whose clock runs 13 h ahead writes every row as if it were held back. The same
        words forwarded yesterday, or without a sent time, do not stop a new text."""
        phone = FakePhone("Pixel 7")
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        ahead = 13 * 3600 * 1000
        yesterday = int(time.time()) * 1000 - 86400 * 1000
        phone.inbox.append({"id": 2, "addr": "+15555550198", "date": yesterday + ahead, "sent": yesterday,
                            "sub": 10, "body": "Your code is 5678"})
        phone.queue[qname("e")] = (int(time.time()), hook_json("+15555550198", "Your code is 5678", 10, 0))
        tick(fw)
        self.assertEqual(len(sent), 2)
        self.age(fw, 3600)
        now_ms = int(time.time()) * 1000
        phone.inbox.append({"id": 3, "addr": "+15555550198", "date": now_ms + ahead, "sent": now_ms - 4000,
                            "sub": 10, "body": "Your code is 5678"})
        tick(fw)
        self.assertEqual(len(sent), 3)
        # Its own hook copy is still known by the sent time.
        phone.queue[qname("9")] = (int(time.time()), hook_json("+15555550198", "Your code is 5678", 10, now_ms - 4000))
        tick(fw, inbox=False)
        self.assertEqual(len(sent), 3)
        self.assertEqual(len(self.skip_lines()), 1)

    def test_inbox_rows_are_never_copies_of_each_other(self) -> None:
        """No hook. Two texts with the same words sent 1 s apart, on a phone whose clock runs 13 h
        ahead (every row looks written long after it was sent), and two more held back by the
        network for a day: four rows, four texts. Being late makes a row no copy of another row."""
        phone = FakePhone("Pixel 7", root=False)
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        now_ms = int(time.time()) * 1000
        ahead, day = 13 * 3600 * 1000, 86400 * 1000
        for msg_id, sent_ms, date in ((2, now_ms - 5000, now_ms - 5000 + ahead), (3, now_ms - 4000, now_ms - 4000 + ahead),
                                      (4, now_ms - day, now_ms - 3000), (5, now_ms - day + 1000, now_ms - 2000)):
            phone.inbox.append({"id": msg_id, "addr": "+15555550199", "date": date, "sent": sent_ms, "sub": 10,
                                "body": "Your code is 9999"})
        tick(fw)
        self.assertEqual(len(sent), 4)
        self.assertEqual(self.skip_lines(), [])

    def test_copies_in_the_other_order_each_find_their_own_text(self) -> None:
        """Three texts alike sent 2 s apart go out from the hook; their inbox rows come newest
        first. Each row is the copy of the text with its own sent time, so all three are skipped."""
        phone = FakePhone("Pixel 7")
        phone.inbox.append({"id": 1, "addr": "+15555550190", "date": 1, "sub": 10, "body": "OLD"})
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        t = int(time.time()) * 1000 - 60000
        text = "Your code is 2468"
        for ch, at in (("a", t), ("b", t + 2000), ("c", t + 4000)):
            phone.queue[qname(ch)] = (int(time.time()), hook_json("+15555550189", text, 10, at))
        tick(fw, inbox=False)
        self.assertEqual(len(sent), 3)
        for msg_id, at in ((2, t + 4000), (3, t + 2000), (4, t)):
            phone.inbox.append({"id": msg_id, "addr": "+15555550189", "date": t + 10000 + msg_id, "sent": at,
                                "sub": 10, "body": text})
        tick(fw)
        self.assertEqual(len(sent), 3)
        records = fw.records(sf.sms_key(P1, "+15555550189", text))
        self.assertEqual({r["id"]: r["copy"].split("@")[0] for r in records},
                         {qname("a")[:12]: "inbox/4", qname("b")[:12]: "inbox/3", qname("c")[:12]: "inbox/2"})
        # Within 2 s but not the same time: the nearest one still free.
        phone.queue[qname("d")] = (int(time.time()), hook_json("+15555550189", text, 10, t + 5000))
        phone.queue[qname("e")] = (int(time.time()), hook_json("+15555550189", text, 10, t + 7000))
        tick(fw, inbox=False)
        phone.inbox.append({"id": 5, "addr": "+15555550189", "date": t + 20000, "sent": t + 6500, "sub": 10,
                            "body": text})
        tick(fw)
        self.assertEqual(len(sent), 5)
        records = fw.records(sf.sms_key(P1, "+15555550189", text))
        self.assertEqual([r["copy"].split("@")[0] for r in records if r["id"] == qname("e")[:12]], ["inbox/5"])

    def test_sent_times_are_forgotten_after_their_time(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        phone.queue[qname("d")] = (int(time.time()), hook_json("+15555550194", "KEEP-ME",
                                                                10, int(time.time() * 1000)))
        tick(fw, inbox=False)
        self.assertEqual(len(fw.state["forwarded"]), 1)
        self.age(fw, sf.SENT_KEEP_SEC - 3600)
        tick(fw, inbox=False)
        self.assertEqual(len(fw.state["forwarded"]), 1)
        self.age(fw, 7200)
        tick(fw, inbox=False)
        self.assertEqual(fw.state["forwarded"], {})
        self.assertEqual(json.loads(sf.STATE.read_text(encoding="utf-8"))["forwarded"], {})

    def test_state_from_an_older_version_is_dropped(self) -> None:
        """`dedup` (the words alone) and `sent` (no source) of older versions match nothing."""
        key = sf.sms_key(P1, "+15555550199", "OLD-STATE")
        sf.write_json(sf.STATE, {"phones": {}, "dedup": {key: int(time.time())},
                                 "sent": {key: [[int(time.time()), int(time.time())]]}})
        fw, _, _ = self.forwarder(FakeAdb({}))
        self.assertNotIn("dedup", fw.state)
        self.assertNotIn("sent", fw.state)
        self.assertEqual(fw.state["forwarded"], {})
        tick(fw)
        saved = json.loads(sf.STATE.read_text(encoding="utf-8"))
        self.assertEqual((saved.get("dedup"), saved.get("sent"), saved["forwarded"]), (None, None, {}))

    def test_dry_run_changes_nothing(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        state_before = sf.STATE.read_bytes()
        health_before = sf.HEALTH.read_bytes()
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550185", "DRY-HOOK"))
        phone.inbox.append({"id": 1, "addr": "+15555550186", "date": int(time.time() * 1000), "sub": 10,
                            "body": "DRY-INBOX"})
        dry, dry_sent, _ = self.forwarder(adb, dry_run=True)
        tick(dry)
        self.assertEqual(dry_sent, [])
        self.assertEqual(len(phone.queue), 1)
        self.assertEqual(sf.STATE.read_bytes(), state_before)
        self.assertEqual(sf.HEALTH.read_bytes(), health_before)
        log = self.log_text()
        self.assertEqual(log.count("dry-run would forward"), 2)
        self.assertNotIn("DRY-", log)
        # A phone never seen before: the dry run only reports what would be skipped.
        phone2 = FakePhone("Pixel 9")
        phone2.queue[qname("b")] = (1, hook_json("+15555550187", "DRY-BACKLOG"))
        adb.phones[P2], adb.states[P2] = phone2, "device"
        dry2, dry_sent2, _ = self.forwarder(adb, dry_run=True)
        tick(dry2)
        self.assertEqual((dry_sent2, len(phone2.queue)), ([], 1))
        self.assertEqual(sf.STATE.read_bytes(), state_before)

    def test_only_one_instance(self) -> None:
        first = sf.acquire_lock()
        self.assertIsNotNone(first)
        self.assertIsNone(sf.acquire_lock())
        first.close()
        again = sf.acquire_lock()
        self.assertIsNotNone(again)
        again.close()

    def test_main_once_exits_when_locked(self) -> None:
        holder = sf.acquire_lock()
        self.addCleanup(holder.close)
        with mock.patch.object(sf, "Forwarder", side_effect=AssertionError("must not start")):
            self.assertEqual(sf.main(["--once"]), 0)
        self.assertIn("holds the lock", self.log_text())


class LanguageTests(Base):
    def test_language_codes(self) -> None:
        for given, want in {"en": "en", "zh-TW": "zh-TW", "zh_tw": "zh-TW", "zh-Hant": "zh-TW", "zh": "zh-TW",
                            "zh-HK": "zh-TW", "zh-CN": "zh-CN", "zh_Hans": "zh-CN", "zh-SG": "zh-CN",
                            "JA": "ja", "ja-JP": "ja", "ko-KR": "ko", "es-MX": "es", "fr_CA": "fr",
                            "de-AT": "de", "pt-BR": "pt", "xx": "en", "": "en", "  ": "en"}.items():
            self.assertEqual(sf.normalize_lang(given), want, given)

    def test_all_nine_languages_are_complete(self) -> None:
        self.assertEqual(sorted(sf.TEXTS), sorted(["en", "zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt"]))
        now = time.time()
        titles = set()
        for lang, texts in sf.TEXTS.items():
            self.assertEqual(set(texts), set(sf.TEXTS["en"]), lang)
            self.assertTrue(all(v.strip() for v in texts.values()), lang)
            title, text = sf.format_sms(lang, "+15555550123", "+15555550100", "Body stays as it is: 你好 ¡hola!",
                                        P1, "Pixel 7", int((now - 3600) * 1000), now)
            titles.add(title)
            lines = text.split("\n")
            self.assertEqual(len(lines), 5, lang)
            for line, key, value in zip(lines, ("from", "to", "text", "received", "device"),
                                        ("+15555550123", "+15555550100", "Body stays as it is: 你好 ¡hola!",
                                         f"({texts['late']})", f"Pixel 7 ({P1})")):
                self.assertTrue(line.startswith(texts[key] + texts["sep"]), (lang, line))
                self.assertTrue(line.endswith(value), (lang, line))
            flood_title, flood = sf.format_flood(lang, P1, "Pixel 7", 25)
            self.assertEqual(flood_title, texts["flood_title"])
            self.assertIn(f"Pixel 7 ({P1})", flood)
            self.assertIn("25", flood)
        self.assertEqual(len(titles), 9)
        self.assertEqual(sf.format_sms("no-such", "a", "", "b", P1, "", 0, now)[0], "New SMS")

    def test_sms_lang_wins_over_the_agent(self) -> None:
        asked = []
        lang = sf.Language("zh_CN", lambda: asked.append(1) or "ja")
        self.assertEqual(lang.code(), "zh-CN")
        self.assertEqual(asked, [])
        self.assertEqual(sf.Language("klingon", lambda: "ja").code(), "en")

    def test_agent_language_waits_then_falls_back_to_english(self) -> None:
        answer = {"v": None}
        asked = []

        def fetch():
            asked.append(1)
            return answer["v"]

        lang = sf.Language("", fetch)
        self.assertIsNone(lang.code())  # agent not answering yet: messages wait
        self.assertEqual(len(asked), sf.LANG_TRIES)  # asked again at once before waiting
        lang.waiting_since -= sf.LANG_WAIT_SEC  # still nothing after the whole wait
        self.assertEqual(lang.code(), "en")
        answer["v"] = "pt-BR"
        self.assertEqual(lang.code(), "en")  # asked again only after a pause
        lang.next_check = 0
        self.assertEqual(lang.code(), "pt")
        answer["v"] = None  # agent stops: the last known language stays
        lang.next_check = 0
        self.assertEqual(lang.code(), "pt")
        answer["v"] = "zh-TW"  # changed in the web console
        lang.next_check = 0
        self.assertEqual(lang.code(), "zh-TW")
        self.assertEqual(sf.Language("").code(), "en")

        def broken():
            raise OSError("down")

        self.assertIsNone(sf.Language("", broken).code())

    def test_messages_wait_for_the_agents_language(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        answer = {"v": None}
        lang = sf.Language("", lambda: answer["v"])
        fw, sent, _ = self.forwarder(adb, lang=lang.code)
        tick(fw)
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550123", "Waits for the language 1"))
        phone.inbox.append({"id": 1, "addr": "+15555550124", "date": int(time.time() * 1000), "sub": 10,
                            "body": "Waits for the language 2"})
        tick(fw)
        # Not sent in a guessed language: both stay where they are.
        self.assertEqual(sent, [])
        self.assertEqual(len(phone.queue), 1)
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 0)
        self.assertIn("language is not known yet", self.log_text())
        answer["v"] = "de"
        lang.next_check = 0
        tick(fw)
        self.assertEqual([title for title, _ in sent], ["Neue SMS", "Neue SMS"])
        self.assertEqual((phone.queue, fw.state["phones"][P1]["inbox_id"]), ({}, 1))

    def test_forwarded_message_uses_the_chosen_language(self) -> None:
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb, lang=sf.Language("zh-TW").code)
        tick(fw)
        phone.inbox.append({"id": 1, "addr": "+15555550123", "date": int(time.time() * 1000), "sub": 10,
                            "body": "Text is not translated"})
        tick(fw)
        self.assertEqual(sent[0][0], "新簡訊")
        self.assertEqual(sent[0][1].split("\n"), ["寄件人：+15555550123", "收件號碼：+15555550100",
                                                  "簡訊原文：Text is not translated", f"裝置：Pixel 7 ({P1})"])


def hook_status(state: str = "live", reason: str = "ok", at_ms: int = 1700000000000, **extra) -> str:
    """A status file as SmsRilHook writes it (made-up phone)."""
    obj = {"v": 1, "at": at_ms, "boot_ms": at_ms - 60000, "state": state, "reason": reason, "sdk": 36,
           "release": "16", "manufacturer": "Test", "brand": "test", "model": "Test Phone", "rom": "android",
           "chip": "Test", "subclasses": ["com.android.internal.telephony.gsm.GsmInboundSmsHandler"],
           "unlocked": ["InboundSmsHandler.dispatchIntent(7)"],
           "locked": ["InboundSmsHandler.filterSms(6)", "InboundSmsHandler.filterSms(7)"],
           "locked_kind": "filter", "block": "args", "overrides": [], "queue": "ok"}
    obj.update(extra)
    return json.dumps(obj)


class HookStatusTests(Base):
    """What each phone's SMS hook found reaches the agent, for the console."""

    def phone(self, **kw) -> FakePhone:
        p = FakePhone("Test Phone", **kw)
        p.hook_answers = True
        # Booted 100 s before 1700000000; the hook wrote its file 60 s after the boot.
        p.boot = (1700000000, 100)
        return p

    def test_parse(self) -> None:
        obj, boot = sf.parse_hook_status(hook_status() + "\n@@BOOT 1700000000 100\n@@END\n")
        self.assertEqual((obj["state"], boot), ("live", 1699999900.0))
        self.assertEqual(sf.parse_hook_status("\n@@BOOT 1700000000 100\n@@END\n"), (None, 1699999900.0))
        self.assertEqual(sf.parse_hook_status("not json\n@@END\n"), (None, None))
        self.assertIsNone(sf.parse_hook_status(hook_status()))
        self.assertIsNone(sf.parse_hook_status(""))

    def test_view(self) -> None:
        live = json.loads(hook_status())
        never = lambda: self.fail("asked whether the phone was unlocked")  # noqa: E731
        boot = 1700000000 - 100
        self.assertEqual(sf.hook_view(live, boot, True, "ok", never), ("live", "ok"))
        self.assertEqual(sf.hook_view(json.loads(hook_status("unlocked", "block_unknown")), boot, True, None, never),
                         ("unlocked", "block_unknown"))
        # A file from before this boot is not believed: the hook did not load this time.
        old = json.loads(hook_status(at_ms=(boot - 3600) * 1000))
        self.assertEqual(sf.hook_view(old, boot, True, "ok", never), ("unlocked", "no_hook"))
        # The hook takes nothing, the inbox still forwards after the unlock.
        self.assertEqual(sf.hook_view(json.loads(hook_status("off", "queue")), boot, True, "ok", never),
                         ("unlocked", "queue"))
        self.assertEqual(sf.hook_view(None, boot, True, None, never), ("unlocked", "no_hook"))
        self.assertEqual(sf.hook_view(None, None, False, "ok", never), ("unlocked", "no_root"))
        # Unlocked and the inbox cannot be read either: nothing goes out.
        self.assertEqual(sf.hook_view(None, boot, False, "error", lambda: True), ("off", "inbox"))
        # Still locked since the boot: the inbox will be readable after the unlock.
        self.assertEqual(sf.hook_view(None, boot, True, "error", lambda: False), ("unlocked", "no_hook"))
        # Odd words from the phone are not passed on.
        odd = json.loads(hook_status("live", "Text; rm -rf"))
        self.assertEqual(sf.hook_view(odd, boot, True, "ok", never), ("live", "ok"))
        self.assertEqual(sf.hook_view(json.loads(hook_status("weird", "ok")), boot, True, "ok", never),
                         ("unlocked", "ok"))

    def test_report_says_no_text_number_or_name(self) -> None:
        obj = json.loads(hook_status(model="Owner's\nPhone", release="16\u202e", unlocked=["a"] * 20))
        rep = sf.hook_report(P1, "Pixel\u0007 9", "live", "ok", obj)
        self.assertEqual(set(rep), {"serial", "device", "state", "reason", "android", "sdk", "rom", "chip",
                                    "unlocked_hooks", "locked_hooks", "locked_kind", "block"})
        self.assertEqual((rep["device"], rep["android"], rep["sdk"]), ("Pixel 9", "16", 36))
        self.assertEqual(len(rep["unlocked_hooks"]), 8)
        self.assertEqual(sf.hook_report(P1, "", "unlocked", "no_root", None)["locked_hooks"], [])

    def test_forwarder_reports_once_and_again_when_it_changes(self) -> None:
        phone = self.phone()
        phone.hook = hook_status()
        reports: list[dict] = []
        fw, sent, _ = self.forwarder(FakeAdb({P1: phone}), report_fn=lambda p: reports.append(p) or 200)
        tick(fw)
        self.assertEqual([(r["serial"], r["state"], r["reason"]) for r in reports], [(P1, "live", "ok")])
        self.assertEqual(reports[0]["locked_hooks"], ["InboundSmsHandler.filterSms(6)", "InboundSmsHandler.filterSms(7)"])
        tick(fw)
        self.assertEqual(len(reports), 1, "read once a minute")
        fw.next_hook[P1] = 0
        tick(fw)
        self.assertEqual(len(reports), 1, "unchanged: not sent again so soon")
        phone.hook = hook_status("unlocked", "no_locked_hook")
        fw.next_hook[P1] = 0
        tick(fw)
        self.assertEqual(reports[-1]["state"], "unlocked")
        self.assertEqual(sf.read_json(sf.HEALTH)["phones"][P1]["sms_hook"], "unlocked")
        self.assertEqual(sent, [])
        self.assertIn(f"sms hook {P1}: unlocked (no_locked_hook)", self.log_text())

    def test_no_root_and_no_su_are_reported(self) -> None:
        reports: list[dict] = []
        fw, _, _ = self.forwarder(FakeAdb({P1: self.phone(root=False)}), report_fn=lambda p: reports.append(p) or 200)
        tick(fw)
        self.assertEqual((reports[0]["state"], reports[0]["reason"]), ("unlocked", "no_root"))
        self.patch("USE_SU", False)
        reports.clear()
        fw, _, _ = self.forwarder(FakeAdb({P1: self.phone()}), report_fn=lambda p: reports.append(p) or 200)
        tick(fw)
        self.assertEqual(reports[0]["reason"], "no_root")

    def test_an_answer_cut_short_is_not_reported(self) -> None:
        phone = self.phone()
        phone.hook_answers = False
        reports: list[dict] = []
        fw, _, _ = self.forwarder(FakeAdb({P1: phone}), report_fn=lambda p: reports.append(p) or 200)
        tick(fw)
        self.assertEqual(reports, [])

    def test_an_older_agent_is_asked_again_an_hour_later(self) -> None:
        phone = self.phone()
        phone.hook = hook_status()
        calls: list[dict] = []
        fw, _, _ = self.forwarder(FakeAdb({P1: phone}), report_fn=lambda p: calls.append(p) or 404)
        tick(fw)
        self.assertEqual(len(calls), 1)
        fw.next_hook[P1] = 0
        tick(fw)
        self.assertEqual(len(calls), 1)
        self.assertGreater(fw.hook_paused_until, time.time() + 3000)

    def test_dry_run_reports_nothing(self) -> None:
        phone = self.phone()
        phone.hook = hook_status()
        calls: list[dict] = []
        fw, _, _ = self.forwarder(FakeAdb({P1: phone}), report_fn=lambda p: calls.append(p) or 200, dry_run=True)
        tick(fw)
        self.assertEqual(calls, [])

    def test_the_hook_read_touches_nothing_on_the_phone(self) -> None:
        self.assertNotRegex(sf.HOOK_READ, r"\b(rm|mkdir|chown|chmod|chcon|touch|mv|cp)\b")
        self.assertNotIn("'", sf.HOOK_READ)


class EditionTests(Base):
    """Phone-only edition is left alone. Retail names replace a saved model code."""

    def test_phone_model_prefers_the_retail_name_in_one_shell(self) -> None:
        calls = []

        def adb(args, timeout=20):
            calls.append(args)
            self.assertEqual(len(args), 4)
            self.assertEqual(args[3], sf.MODEL_QUERY)
            lines = [
                "@@PROP ro.product.marketname Redmi K60 Ultra",
                "@@PROP ro.product.vendor.marketname ",
                "@@PROP ro.product.odm.marketname ",
                "@@PROP ro.config.marketing_name ",
                "@@PROP ro.product.model 23078PND5G",
            ]
            return 0, "\n".join(lines) + "\n", ""

        self.assertEqual(sf.phone_model(adb, P1), "Redmi K60 Ultra")
        self.assertEqual(len(calls), 1)
        for prop in sf.MODEL_PROPS:
            self.assertIn(prop, calls[0][3])

    def test_phone_model_skips_blanks_and_falls_back_to_the_model(self) -> None:
        later = (
            "@@PROP ro.product.marketname \n"
            "@@PROP ro.product.vendor.marketname    \n"
            "@@PROP ro.product.odm.marketname \n"
            "@@PROP ro.config.marketing_name  Redmi K60 Ultra \n"
            "@@PROP ro.product.model 23078PND5G\n"
        )
        self.assertEqual(sf.phone_model(lambda args, timeout=20: (0, later, ""), P1), "Redmi K60 Ultra")
        blank = "".join(f"@@PROP {prop} \n" for prop in sf.MODEL_PROPS[:-1])
        blank += "@@PROP ro.product.model Pixel 7\n"
        self.assertEqual(sf.phone_model(lambda args, timeout=20: (0, blank, ""), P1), "Pixel 7")
        noisy = (
            "@@PROP ro.product.marketname \x07\n"
            "@@PROP ro.product.vendor.marketname Pixel 7\n"
            "@@PROP ro.product.odm.marketname \n"
            "@@PROP ro.config.marketing_name \n"
            "@@PROP ro.product.model 23078PND5G\n"
        )
        self.assertEqual(sf.phone_model(lambda args, timeout=20: (0, noisy, ""), P1), "Pixel 7")
        self.assertEqual(sf.phone_model(lambda args, timeout=20: (1, "", "fail"), P1), "")

    def test_edition_follows_the_installed_app_unless_uplink_is_enabled(self) -> None:
        self.assertIs(sf.edition_is_standalone(True, None), True)
        self.assertIs(sf.edition_is_standalone(False, None), False)
        self.assertIsNone(sf.edition_is_standalone(None, None))
        alone = {sf.MODULE_STANDALONE: "enabled", sf.MODULE_UPLINK: "absent"}
        self.assertIs(sf.edition_is_standalone(True, alone), True)
        self.assertIs(sf.edition_is_standalone(None, alone), True)
        switched = {sf.MODULE_STANDALONE: "enabled", sf.MODULE_UPLINK: "enabled"}
        self.assertIs(sf.edition_is_standalone(True, switched), False)
        self.assertIs(sf.edition_is_standalone(None, switched), False)
        leftover = {sf.MODULE_STANDALONE: "enabled", sf.MODULE_UPLINK: "disabled"}
        self.assertIs(sf.edition_is_standalone(False, leftover), False)
        disabled = {sf.MODULE_STANDALONE: "disabled", sf.MODULE_UPLINK: "absent"}
        self.assertIs(sf.edition_is_standalone(True, disabled), True)
        self.assertIs(sf.edition_is_standalone(None, disabled), False)
        listing = (
            f"@@MOD {sf.MODULE_STANDALONE} dir\n"
            f"@@MOD {sf.MODULE_UPLINK} dir\n"
            f"@@MOD {sf.MODULE_UPLINK} remove\n"
            "@@END\n"
        )
        self.assertEqual(sf.parse_modules(listing), {
            sf.MODULE_STANDALONE: "enabled", sf.MODULE_UPLINK: "disabled"})
        self.assertIsNone(sf.parse_modules(f"@@MOD {sf.MODULE_STANDALONE} dir\n"))
        self.assertNotIn("'", sf.MODULE_PROBE)
        self.assertNotIn("'", sf.PKG_PROBE)
        self.assertTrue(sf.package_has_standalone(
            "Service: com.pixelcallai.streamer.BageoModeTileService\n@@PKG 0\n"))
        self.assertIs(sf.package_has_standalone("Unable to find package\n@@PKG 0\n"), False)
        self.assertIsNone(sf.package_has_standalone("Service: com.pixelcallai.streamer.BageoModeTileService\n"))

    def test_standalone_phone_is_not_read_and_a_computer_phone_still_is(self) -> None:
        alone = FakePhone("23078PND5G")
        alone.market = "Redmi K60 Ultra"
        alone.standalone = True
        alone.modules = {sf.MODULE_STANDALONE: "enabled"}
        alone.hook_answers = True
        alone.hook = hook_status()
        now_ms = int(time.time() * 1000)
        alone.queue[qname("a")] = (int(time.time()), hook_json("+15555550180", "ALONE-TEXT", ts=now_ms))
        alone.inbox.append({"id": 3, "addr": "+15555550180", "date": now_ms, "sub": 10, "body": "ALONE-INBOX"})
        bridge = FakePhone("Pixel 7")
        bridge.modules = {sf.MODULE_UPLINK: "enabled"}
        bridge.hook_answers = True
        bridge.hook = hook_status()
        adb = FakeAdb({P1: alone, P2: bridge})
        reports: list[dict] = []
        fw, sent, _ = self.forwarder(adb, report_fn=lambda payload: reports.append(payload) or 200)

        tick(fw)
        tick(fw)

        alone_cmds = [c for s, c in adb.cmds if s == P1]
        self.assertFalse(any(sf.QUEUE_DIR in c or "rm -f" in c or "content://sms" in c or sf.HOOK_FILE in c
                             for c in alone_cmds))
        self.assertEqual(len(alone.queue), 1)
        self.assertNotIn(P1, [r.get("serial") for r in reports])
        self.assertFalse(fw.state["phones"].get(P1, {}).get("seeded"))
        self.assertIn(f"{P1}: standalone edition", self.log_text())
        self.assertEqual(self.log_text().count(f"{P1}: standalone edition"), 1)
        health = sf.read_json(sf.HEALTH)["phones"][P1]
        self.assertIs(health["standalone"], True)
        self.assertEqual(health["model"], "Redmi K60 Ultra")
        self.assertNotIn("ALONE-TEXT", self.log_text())
        self.assertNotIn("1555550180", self.log_text())

        bridge.queue[qname("b")] = (int(time.time()), hook_json("+15555550181", "BRIDGE-TEXT", ts=now_ms))
        tick(fw)
        self.assertTrue(any("BRIDGE-TEXT" in body for _, body in sent))
        self.assertEqual(bridge.queue, {})
        self.assertIn(P2, [r.get("serial") for r in reports])
        self.assertNotIn("standalone", sf.read_json(sf.HEALTH)["phones"][P2])
        self.assertNotIn("ALONE", "".join(body for _, body in sent))

    def test_standalone_is_detected_without_su(self) -> None:
        self.patch("USE_SU", False)
        phone = FakePhone("Pixel 9")
        phone.standalone = True
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550182", "NO-SU-ALONE"))
        adb = FakeAdb({P1: phone})
        reports: list[dict] = []
        fw, sent, _ = self.forwarder(adb, report_fn=lambda payload: reports.append(payload) or 200)
        tick(fw)
        self.assertEqual([c for _, c in adb.cmds if "su " in c], [])
        self.assertEqual(len(phone.queue), 1)
        self.assertEqual(reports, [])
        self.assertEqual(sent, [])
        self.assertIs(sf.read_json(sf.HEALTH)["phones"][P1]["standalone"], True)
        self.assertIn(sf.PKG_PROBE, [c for _, c in adb.cmds])

    def test_an_enabled_uplink_module_is_the_computer_edition(self) -> None:
        phone = FakePhone("Pixel 7")
        phone.standalone = True
        phone.modules = {sf.MODULE_STANDALONE: "enabled", sf.MODULE_UPLINK: "enabled"}
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550183", "OLD-QUEUE"))
        adb = FakeAdb({P1: phone})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        self.assertEqual((phone.queue, sent), ({}, []))
        self.assertTrue(fw.state["phones"][P1]["seeded"])
        self.assertNotIn("standalone edition", self.log_text())
        self.assertNotIn("standalone", sf.read_json(sf.HEALTH)["phones"][P1])

    def test_a_saved_model_code_is_replaced_with_the_retail_name(self) -> None:
        phone = FakePhone("23078PND5G")
        phone.market = "Redmi K60 Ultra"
        adb = FakeAdb({P1: phone})
        sf.write_json(sf.STATE, {"phones": {
            P1: {"model": "23078PND5G", "seeded": True, "inbox_id": 0, "inbox_date": 0}}, "forwarded": {}})
        fw, sent, _ = self.forwarder(adb)
        tick(fw)
        self.assertEqual(fw.state["phones"][P1]["model"], "Redmi K60 Ultra")
        self.assertEqual(sf.read_json(sf.STATE)["phones"][P1]["model"], "Redmi K60 Ultra")
        queries = [c for _, c in adb.cmds if c == sf.MODEL_QUERY]
        self.assertEqual(len(queries), 1)
        tick(fw)
        self.assertEqual([c for _, c in adb.cmds if c == sf.MODEL_QUERY], queries)
        self.assertEqual(sent, [])

    def test_standalone_check_is_cached_until_the_phone_reconnects(self) -> None:
        phone = FakePhone("Pixel 7")
        phone.standalone = True
        adb = FakeAdb({P1: phone})
        fw, _, _ = self.forwarder(adb)
        tick(fw)
        self.assertEqual(sum(1 for _, c in adb.cmds if c == sf.PKG_PROBE), 1)
        tick(fw)
        self.assertEqual(sum(1 for _, c in adb.cmds if c == sf.PKG_PROBE), 1)
        adb.states[P1] = "offline"
        tick(fw)
        adb.states[P1] = "device"
        tick(fw)
        self.assertEqual(sum(1 for _, c in adb.cmds if c == sf.PKG_PROBE), 2)

    def test_unanswered_edition_probe_does_not_wipe_an_unseeded_or_standalone_phone(self) -> None:
        self.patch("USE_SU", False)
        phone = FakePhone("Pixel 9")
        phone.standalone = True
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550184", "BOOT-ALONE"))
        cut_off = True

        class BootAdb(FakeAdb):
            def __call__(self, args, timeout=20):
                if cut_off and len(args) >= 4 and args[3] == sf.PKG_PROBE:
                    return 1, "", "PackageManager not ready"
                return super().__call__(args, timeout)

        adb = BootAdb({P1: phone})
        reports: list[dict] = []
        fw, sent, _ = self.forwarder(adb, report_fn=lambda payload: reports.append(payload) or 200)
        # Early boot before PackageManager answers: never seeded, queue untouched, not reported.
        tick(fw)
        self.assertFalse(fw.state["phones"].get(P1, {}).get("seeded"))
        self.assertEqual(len(phone.queue), 1)
        self.assertEqual(reports, [])
        # Once PackageManager answers on reconnect, standalone is persisted across later hiccups too.
        cut_off = False
        adb.states[P1] = "offline"
        tick(fw)
        adb.states[P1] = "device"
        tick(fw)
        self.assertIs(fw.state["phones"][P1].get("standalone"), True)
        cut_off = True
        adb.states[P1] = "offline"
        tick(fw)
        adb.states[P1] = "device"
        tick(fw)
        self.assertEqual(len(phone.queue), 1)
        self.assertEqual(reports, [])
        self.assertEqual(sent, [])


class AgentTests(Base):
    def setUp(self) -> None:
        super().setUp()
        self.agent = FakeAgent()
        self.addCleanup(self.agent.close)
        self.patch("AGENT_URL", self.agent.url)

    def test_deliver_success(self) -> None:
        ok, via = sf.deliver("New SMS", "From: +15555550123\nMessage: 測試 ✓")
        self.assertTrue(ok, via)
        req = self.agent.requests[-1]
        self.assertEqual((req["method"], req["path"]), ("POST", "/calls/api/notify/send"))
        self.assertEqual(json.loads(req["body"].decode("utf-8")),
                         {"title": "New SMS", "body": "From: +15555550123\nMessage: 測試 ✓"})
        self.assertTrue(req["headers"]["content-type"].startswith("application/json"))
        self.assertNotIn("authorization", req["headers"])

    def test_deliver_with_sender_and_text(self) -> None:
        ok, via = sf.deliver("New SMS", "From: +15555550123\nMessage: 測試 ✓", "+15555550123", "測試 ✓",
                             to="+15555550100", serial=P1, device="Pixel 7", received_ms=1700000000111,
                             ref="abc-19675", sub_id=2)
        self.assertTrue(ok, via)
        self.assertEqual(self.sent_json(), {"title": "New SMS", "body": "From: +15555550123\nMessage: 測試 ✓",
                                            "kind": "sms", "from": "+15555550123", "text": "測試 ✓",
                                            "to": "+15555550100", "serial": P1, "device": "Pixel 7",
                                            "received_ms": 1700000000111, "ref": "abc-19675", "sub_id": 2})
        # Only the sender and the text: the other parts go out empty, no SIM.
        self.deliver_with("t", "b", "+15555550123", "x")
        self.assertEqual(self.sent_json(), {"title": "t", "body": "b", "kind": "sms", "from": "+15555550123",
                                            "text": "x", "to": "", "serial": "", "device": "",
                                            "received_ms": 0, "ref": ""})

    def test_deliver_says_the_sent_time_when_known(self) -> None:
        sf.deliver("t", "b", "+15555550123", "x", received_ms=1700000000111, sent_ms=1700000000000)
        self.assertEqual(self.sent_json()["sent_ms"], 1700000000000)
        sf.deliver("t", "b", "+15555550123", "x", sent_ms=1)  # not a time: left out
        self.assertNotIn("sent_ms", self.sent_json())

    def test_deliver_without_sender_and_text_keeps_the_old_request(self) -> None:
        self.assertTrue(sf.deliver("Notice", "plain")[0])
        self.assertEqual(self.sent_json(), {"title": "Notice", "body": "plain"})

    def test_deliver_sends_the_whole_text(self) -> None:
        """The agent tells copies apart by the whole text (it cuts it only for showing): two long
        texts that differ only after 2000 characters reach it different."""
        for char in ("x", "測", "😀"):
            self.deliver_with("t", "b", "+15555550123", char * 2050 + "A")
            self.assertEqual(self.sent_json()["text"], char * 2050 + "A")
        # Longer than any text a phone takes: cut.
        self.deliver_with("t", "b", "+15555550123", "y" * (sf.SMS_TEXT_MAX + 5))
        self.assertEqual(self.sent_json()["text"], "y" * sf.SMS_TEXT_MAX)

    def test_sms_ref_names_the_source_and_the_message_there(self) -> None:
        key = sf.sms_key(P1, "+15555550123", "TEST-CODE 000000")
        ref = sf.sms_ref("inbox", key, "7@1700000000111")
        self.assertEqual(ref, f"inbox:{key}-7@1700000000111")
        # Sent again (the notification failed): the same ref. Another row, even with the same
        # words, another source, or another text: another ref.
        self.assertEqual(sf.sms_ref("inbox", key, "7@1700000000111"), ref)
        self.assertNotEqual(sf.sms_ref("inbox", key, "8@1700000000111"), ref)
        self.assertNotEqual(sf.sms_ref("hook", key, "7@1700000000111"), ref)
        self.assertNotEqual(sf.sms_ref("inbox", sf.sms_key(P1, "+15555550123", "OTHER"), "7@1700000000111"), ref)

    def test_a_copy_the_agent_already_has_counts_as_delivered(self) -> None:
        """The agent answers a copy it has already taken with 200 {"ok": true, "skipped": "duplicate"}:
        the hook file goes, the inbox cursor moves on, nothing is sent again, no failure is noted."""
        self.agent.health = (200, {"active_call_count": 0, "language": "en"})
        self.agent.notify = (200, {"ok": True, "skipped": "duplicate"})
        phone = FakePhone("Pixel 7")
        fw = sf.Forwarder(adb=FakeAdb({P1: phone}))
        tick(fw)
        stamp = int(time.time()) * 1000 - 5000
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550123", "AGENT-COPY 1", 10, stamp))
        phone.inbox.append({"id": 1, "addr": "+15555550124", "date": stamp + 1000, "sent": stamp, "sub": 10,
                            "body": "AGENT-COPY 2"})
        tick(fw)
        posts = lambda: [r for r in self.agent.requests if r["path"] == "/calls/api/notify/send"]
        self.assertEqual(len(posts()), 2)
        self.assertEqual((phone.queue, fw.state["phones"][P1]["inbox_id"]), ({}, 1))
        health = sf.read_json(sf.HEALTH)
        self.assertEqual((health["notify_ok"], health["notify_error"]), (True, ""))
        self.assertNotIn("deliver failed", self.log_text())
        self.assertEqual(self.log_text().count("the agent already has it"), 2)
        tick(fw)
        tick(fw)
        self.assertEqual(len(posts()), 2)
        # Kept as handled copies, not as messages a later copy could be matched to.
        for text, sender in (("AGENT-COPY 1", "+15555550123"), ("AGENT-COPY 2", "+15555550124")):
            self.assertEqual([r["copy"] for r in fw.records(sf.sms_key(P1, sender, text))], [sf.COPY_AT_AGENT])

    def test_a_copy_the_agent_has_stands_for_no_other_text(self) -> None:
        """The forwarder's own history is gone (a new computer, say) but the agent has the hook's
        text A. The inbox row of A is answered as a copy. A second text alike to the second that
        only the hook took (file B) must still go out: the agent's copy stands for nothing."""
        self.agent.health = (200, {"active_call_count": 0, "language": "en"})
        stamp = int(time.time()) * 1000 - 5000
        self.agent.notify = lambda req: (200, {"ok": True, "skipped": "duplicate"} if req.get("ref", "").startswith("inbox:")
                                         else {"ok": True})
        phone = FakePhone("Pixel 7")
        fw = sf.Forwarder(adb=FakeAdb({P1: phone}))
        tick(fw)
        phone.inbox.append({"id": 1, "addr": "+15555550123", "date": stamp + 1000, "sent": stamp, "sub": 10,
                            "body": "SAME-SECOND"})
        tick(fw)
        phone.queue[qname("b")] = (int(time.time()), hook_json("+15555550123", "SAME-SECOND", 10, stamp))
        tick(fw)
        refs = [d["ref"].split(":")[0] for d in self.agent.sent() if d.get("text") == "SAME-SECOND"]
        self.assertEqual(refs, ["inbox", "hook"])
        self.assertEqual(phone.queue, {})
        self.assertIn("forwarded TESTSERIAL0001 hook=", self.log_text())

    def test_the_original_that_failed_is_sent_again_after_its_copy_was_taken(self) -> None:
        """The inbox row of A reaches the agent but no channel takes it. Then the hook's file of A
        comes, and the agent answers it as a copy of the row it keeps. The row is tried again and
        gets through: the copy does not make the forwarder skip it."""
        self.agent.health = (200, {"active_call_count": 0, "language": "en"})
        stamp = int(time.time()) * 1000 - 5000
        phone = FakePhone("Pixel 7")
        fw = sf.Forwarder(adb=FakeAdb({P1: phone}))
        tick(fw)
        self.agent.notify = (200, {"ok": False})
        phone.inbox.append({"id": 1, "addr": "+15555550123", "date": stamp + 1000, "sent": stamp, "sub": 10,
                            "body": "RETRY-ME"})
        tick(fw)
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 0)
        self.agent.notify = lambda req: (200, {"ok": True, "skipped": "duplicate"} if req.get("ref", "").startswith("hook:")
                                         else {"ok": True})
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550123", "RETRY-ME", 10, stamp))
        tick(fw)
        refs = [d["ref"].split(":")[0] for d in self.agent.sent() if d.get("text") == "RETRY-ME"]
        self.assertEqual(refs[-2:], ["hook", "inbox"])
        self.assertEqual((phone.queue, fw.state["phones"][P1]["inbox_id"]), ({}, 1))
        self.assertIs(sf.read_json(sf.HEALTH)["notify_ok"], True)
        self.assertIn("forwarded TESTSERIAL0001 inbox=1", self.log_text())

    def deliver_with(self, title: str, body: str, sender: str, text: str):
        return sf.deliver(title, body, sender=sender, text=text)

    def sent_json(self) -> dict:
        return json.loads(self.agent.requests[-1]["body"].decode("utf-8"))

    def test_bearer_token(self) -> None:
        self.patch("AGENT_TOKEN", "test-token-123")
        self.assertTrue(sf.deliver("t", "b")[0])
        self.assertEqual(self.agent.requests[-1]["headers"]["authorization"], "Bearer test-token-123")
        sf.agent_health()
        self.assertEqual(self.agent.requests[-1]["path"], "/health")
        self.assertEqual(self.agent.requests[-1]["headers"]["authorization"], "Bearer test-token-123")

    def test_ok_false_is_not_delivered(self) -> None:
        self.agent.notify = (200, {"ok": False})
        ok, via = sf.deliver("t", "b")
        self.assertFalse(ok)
        self.assertIn("no notification channel", via)

    def test_failures_are_not_delivered(self) -> None:
        for reply in ((401, {"error": "unauthorized"}), (400, {"ok": False, "error": "body is empty"}),
                      (500, {"error": "boom"}), (502, "<html>bad gateway</html>"), (200, "not json"),
                      (200, {"ok": "true"}), (200, ["ok"]), (200, {}), (204, "")):
            self.agent.notify = reply
            ok, via = sf.deliver("t", "b")
            self.assertFalse(ok, reply)
            self.assertTrue(via.startswith("agent"), via)
        self.agent.notify = (401, {"error": "unauthorized"})
        self.assertIn("AGENT_TOKEN", sf.deliver("t", "b")[1])

    def test_401_says_why(self) -> None:
        self.agent.notify = (401, {"error": "unauthorized"})
        ok, via = sf.deliver("t", "b")
        self.assertFalse(ok)
        self.assertIn("AGENT_TOKEN is not set", via)
        self.patch("AGENT_TOKEN", "wrong-token-456")
        ok, via = sf.deliver("t", "b")
        self.assertFalse(ok)
        self.assertIn("does not accept AGENT_TOKEN", via)
        self.assertNotIn("wrong-token-456", via)

    def test_local_agent_token_from_settings_or_env(self) -> None:
        root = self.home / "bageo-dir"
        cfg_dir = root / "data" / "calls" / "config"
        cfg_dir.mkdir(parents=True)
        (root / ".env").write_text("CALLS_UI_TOKEN='from-env-token'\n", encoding="utf-8")
        self.patch("LOCAL_AGENT_DIRS", [root])
        self.assertEqual(sf.local_agent_token(), "from-env-token")
        (cfg_dir / "settings.json").write_text('{"ui_password": "from-settings-pw"}', encoding="utf-8")
        self.assertEqual(sf.local_agent_token(), "from-settings-pw")
        # Not used for a remote host.
        self.patch("AGENT_URL", "http://198.51.100.10:8787")
        self.assertEqual(sf.local_agent_token(), "")

    def test_401_reaches_the_log_and_health(self) -> None:
        self.agent.health = (200, {"active_call_count": 0, "language": "en"})
        self.agent.notify = (401, {"error": "unauthorized"})
        phone = FakePhone("Pixel 7")
        fw = sf.Forwarder(adb=FakeAdb({P1: phone}))
        tick(fw)
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550123", "WAITS-FOR-THE-PASSWORD"))
        tick(fw)
        health = sf.read_json(sf.HEALTH)
        self.assertIs(health["notify_ok"], False)
        self.assertIs(health["agent_auth_rejected"], True)
        self.assertIn("AGENT_TOKEN is not set", health["notify_error"])
        self.assertIn("AGENT_TOKEN is not set", self.log_text())
        self.assertEqual(len(phone.queue), 1)
        # Once the agent accepts it, the message goes out and the warning clears.
        self.agent.notify = (200, {"ok": True})
        tick(fw)
        health = sf.read_json(sf.HEALTH)
        self.assertEqual((health["notify_ok"], health["notify_error"], health["agent_auth_rejected"]), (True, "", False))
        self.assertEqual(phone.queue, {})

    def test_agent_down(self) -> None:
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        self.patch("AGENT_URL", f"http://127.0.0.1:{port}")
        self.patch("HEALTH_TIMEOUT", 0.5)
        self.patch("SEND_TIMEOUT", 0.5)
        ok, via = sf.deliver("t", "b")
        self.assertFalse(ok)
        self.assertIn("no answer", via)
        self.assertIsNone(sf.agent_health())
        self.assertFalse(sf.agent_in_call())
        self.assertIsNone(sf.agent_language())
        self.assertEqual(sf.agent_adb_path(), "")

    def test_health_fields(self) -> None:
        self.agent.health = (200, {"active_call_count": 2, "language": "zh-TW"})
        self.assertTrue(sf.agent_in_call())
        self.assertEqual(sf.agent_language(), "zh-TW")
        self.assertEqual(self.agent.requests[-1]["method"], "GET")
        self.agent.health = (200, {"active_call_count": 0})
        self.assertFalse(sf.agent_in_call())
        self.assertIsNone(sf.agent_language())
        for odd in ((200, {"active_call_count": "many"}), (200, {"active_call_count": None}),
                    (200, "not json"), (200, [1]), (500, {"active_call_count": 3})):
            self.agent.health = odd
            self.assertFalse(sf.agent_in_call(), odd)

    def test_agent_time_zone_from_health(self) -> None:
        self.agent.health = (200, {"active_call_count": 0, "local_time": "2026-11-13T07:52:22+08:00"})
        self.assertEqual(sf.agent_utc_offset().utcoffset(None), dt.timedelta(hours=8))
        zone = sf.AgentZone(sf.agent_utc_offset)
        self.agent.health = (200, {"local_time": "2026-11-13T07:52:22-03:00"})
        self.assertEqual(zone.get().utcoffset(None), dt.timedelta(hours=-3))
        for odd in ({"local_time": "yesterday"}, {"local_time": "2026-11-13T07:52:22"}, {}, {"local_time": 5}):
            self.agent.health = (200, odd)
            self.assertIsNone(sf.agent_utc_offset(), odd)

    def test_forwarder_against_the_agent(self) -> None:
        """The real delivery, call check and language lookup, end to end with the fake agent."""
        self.patch("AGENT_TOKEN", "test-token-123")
        self.agent.health = (200, {"active_call_count": 0, "language": "ja"})
        phone = FakePhone("Pixel 7")
        adb = FakeAdb({P1: phone})
        fw = sf.Forwarder(adb=adb)
        tick(fw)
        self.assertEqual(self.agent.sent(), [])

        # No channel takes it: the message stays queued and the inbox cursor does not move.
        self.agent.notify = (200, {"ok": False})
        now_ms = int(time.time() * 1000)
        phone.queue[qname("a")] = (int(time.time()), hook_json("+15555550123", "AGENT-TEXT 1"))
        phone.inbox.append({"id": 1, "addr": "+15555550124", "date": now_ms, "sub": 10, "body": "AGENT-TEXT 2"})
        tick(fw)
        self.assertEqual(len(phone.queue), 1)
        self.assertEqual(fw.state["phones"][P1]["inbox_id"], 0)
        self.assertEqual(fw.state["forwarded"], {})
        self.assertIs(sf.read_json(sf.HEALTH)["notify_ok"], False)
        self.assertIn("ERROR deliver failed", self.log_text())
        attempts = len(self.agent.sent())
        self.assertGreaterEqual(attempts, 1)

        # A channel is set up: both are delivered, once each, with the agent's language.
        self.agent.notify = (200, {"ok": True})
        tick(fw)
        delivered = self.agent.sent()[attempts:]
        self.assertEqual(len(delivered), 2)
        self.assertEqual({d["title"] for d in delivered}, {"新着SMS"})
        self.assertIn("SMS原文：AGENT-TEXT 1", delivered[0]["body"])
        self.assertIn("SMS原文：AGENT-TEXT 2", delivered[1]["body"])
        self.assertEqual((phone.queue, fw.state["phones"][P1]["inbox_id"]), ({}, 1))
        self.assertIs(sf.read_json(sf.HEALTH)["notify_ok"], True)
        tick(fw)
        self.assertEqual(len(self.agent.sent()), attempts + 2)
        # Tried again after the failure: the same ref, so the agent keeps it once.
        for text in ("AGENT-TEXT 1", "AGENT-TEXT 2"):
            self.assertEqual(len({d["ref"] for d in self.agent.sent() if d.get("text") == text}), 1, text)
        posts = [r for r in self.agent.requests if r["method"] == "POST"]
        self.assertTrue(all(r["headers"]["authorization"] == "Bearer test-token-123" for r in posts))

        # A call starts: the inbox waits, and is read again when the call is over.
        self.agent.health = (200, {"active_call_count": 1, "language": "ja"})
        phone.inbox.append({"id": 2, "addr": "+15555550125", "date": now_ms + 5, "sub": 10, "body": "AGENT-TEXT 3"})
        tick(fw)
        self.assertEqual(len(self.agent.sent()), attempts + 2)
        self.agent.health = (200, {"active_call_count": 0, "language": "ja"})
        tick(fw)
        self.assertEqual(len(self.agent.sent()), attempts + 3)
        self.assertNotIn("AGENT-TEXT", self.log_text())

    @unittest.skipUnless(os.path.exists("/bin/sh"), "needs POSIX /bin/sh")
    def test_model_query_prints_one_line_per_property_in_posix_shell(self):
        script = (
            'getprop() { case "$1" in '
            'ro.product.marketname) printf "%s" "Redmi K60 Ultra" ;; '
            'ro.product.model) printf "%s" "23078PND5G" ;; '
            'esac; }; '
            + sf.MODEL_QUERY
        )
        def shell_adb(args, timeout):
            self.assertEqual(args[:3], ["-s", P1, "shell"])
            proc = subprocess.run(["/bin/sh", "-c", script], capture_output=True, text=True, check=True)
            self.assertEqual(len(proc.stdout.splitlines()), len(sf.MODEL_PROPS))
            return 0, proc.stdout, ""
        self.assertEqual(sf.phone_model(shell_adb, P1), "Redmi K60 Ultra")


if __name__ == "__main__":
    unittest.main()
