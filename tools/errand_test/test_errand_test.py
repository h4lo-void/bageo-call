# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

"""Tests for errand_test.py: no phone, no Bageo, nothing dialed."""

import base64
import contextlib
import io
import json
import shlex
import subprocess
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer

import errand_test as et

TASKS = [
    "Reservar una mesa para 4 a las 19:00",
    "明日の19時に4名で予約できるか聞いてください",
    "اسأل إذا كانوا يفتحون يوم الأحد",
    "Спросите, работают ли они в воскресенье 😀",
    "ถามว่าวันอาทิตย์เปิดไหม",
    "問週日有沒有開 'quote' \"double\" $HOME `x`; rm -rf /",
]


def errand(status, **kw):
    e = {"id": "e0123456789abcdef", "status": status, "call_code": kw.pop("call_code", ""), "attempts": 1}
    e.update(kw)
    return e


class FakeRun:
    """Stands in for subprocess.run: records the command, prints `out`."""

    def __init__(self, out):
        self.out = out
        self.cmds = []

    def __call__(self, cmd, **kw):
        self.cmds.append(cmd)
        return subprocess.CompletedProcess(cmd, 0, stdout=self.out, stderr="")


def as_root(line):
    """What `su -c` runs, split the way the phone's shell splits it (as shlex does)."""
    outer = shlex.split(line)
    assert outer[:2] == ["su", "-c"] and len(outer) == 3, outer
    return shlex.split(outer[2])


class AdbTests(unittest.TestCase):
    def test_a_task_in_any_language_reaches_the_phone_unchanged(self):
        adb = et.AdbBageo("adb", "SERIAL01", "com.pixelcallai.streamer")
        for task in TASKS:
            cmd = adb.command("create", {"number": "+1 202 555 0100", "task": task})
            self.assertEqual(cmd[:4], ["adb", "-s", "SERIAL01", "shell"])
            self.assertEqual(len(cmd), 5)
            remote = as_root(cmd[4])
            self.assertEqual(remote[:6], ["content", "call", "--uri", "content://com.pixelcallai.streamer.errand-test", "--method", "create"])
            self.assertEqual(remote[6], "--arg")
            self.assertTrue(remote[7].startswith("b64:"))
            self.assertRegex(remote[7], r"^b64:[A-Za-z0-9+/=]+$")
            sent = json.loads(base64.b64decode(remote[7][4:]).decode("utf-8"))
            self.assertEqual(sent["task"], task)

    def test_every_action_goes_as_root(self):
        # The entry takes only root: adb's own shell (uid 2000) is refused.
        adb = et.AdbBageo()
        for action, payload in (("enable", None), ("disable", None), ("status", None), ("list", None),
                                ("create", {"number": "+1 202 555 0100", "task": TASKS[1]}),
                                ("live", {"id": "e0123456789abcdef", "after": 2}), ("cancel", {"id": "e0123456789abcdef"}),
                                ("say", {"id": "e0123456789abcdef", "text": TASKS[3]})):
            cmd = adb.command(action, payload)
            self.assertEqual(cmd[:2], ["adb", "shell"])
            self.assertTrue(cmd[2].startswith("su -c "), cmd)
            self.assertEqual(as_root(cmd[2])[:2], ["content", "call"])

    def test_a_package_name_cannot_break_out_of_su(self):
        adb = et.AdbBageo(package="com.example.x'; reboot; echo '")
        remote = as_root(adb.command("status")[2])
        self.assertEqual(remote[3], "content://com.example.x'; reboot; echo '.errand-test")
        self.assertEqual(len(remote), 6)

    def test_actions_without_an_argument_send_none(self):
        adb = et.AdbBageo()
        for action in ("enable", "disable", "status", "list"):
            remote = as_root(adb.command(action)[2])
            self.assertNotIn("--arg", remote)
            self.assertEqual(remote[-1], action)

    def test_an_id_that_is_not_an_errand_id_is_never_sent(self):
        adb = et.AdbBageo()
        for bad in ("", "../x", "e1;reboot", "e1 e2", "a" * 65, "ｅ１"):
            with self.assertRaises(ValueError):
                adb.command("cancel", {"id": bad})

    def test_the_printed_bundle_is_read(self):
        body = {"ok": True, "errand": {"id": "e1", "task": "a}], b={c=d}, 中文 😀"}}
        out = "Result: Bundle[{json=" + json.dumps({"status": 200, "body": body}, ensure_ascii=False) + "}]\n"
        self.assertEqual(et.parse_content_call(out), (200, body))
        refused = 'Result: Bundle[{json={"status":403,"body":{"ok":false,"code":"test_entry_off"}}}]'
        self.assertEqual(et.parse_content_call(refused)[0], 403)
        for out in ("", "Error while accessing provider:com.pixelcallai.streamer.errand-test", "Result: null", "Result: Bundle[{json=not json}]"):
            with self.assertRaises(et.Unreachable):
                et.parse_content_call(out)

    def test_a_call_goes_through_adb_and_comes_back(self):
        fake = FakeRun('Result: Bundle[{json={"status":200,"body":{"ok":true,"on":true,"left_s":3600}}}]\n')
        adb = et.AdbBageo(run=fake)
        self.assertEqual(adb.call("enable"), (200, {"ok": True, "on": True, "left_s": 3600}))
        self.assertEqual(len(fake.cmds), 1)


class Handler(BaseHTTPRequestHandler):
    seen = []

    def log_message(self, *a):
        pass

    def _answer(self, status, body):
        raw = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def _seen(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode("utf-8") if n else ""
        Handler.seen.append((self.command, self.path, dict(self.headers), body))

    def do_GET(self):
        self._seen()
        if self.headers.get("Authorization") != "Bearer pw-test-123":
            return self._answer(401, {"error": "unauthorized", "code": "unauthorized"})
        self._answer(200, {"ok": True, "errands": [errand("done", result={"outcome": "done", "summary": "Abierto el domingo"})]})

    def do_POST(self):
        self._seen()
        if self.headers.get("Content-Type") != "application/json":
            return self._answer(400, {"ok": False, "code": "bad_request"})
        self._answer(200, {"ok": True, "errand": errand("cancelled")})


class HttpTests(unittest.TestCase):
    def setUp(self):
        Handler.seen = []
        self.server = HTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"

    def tearDown(self):
        if self.server is not None:
            self.server.shutdown()
            self.server.server_close()

    def test_the_console_api_is_called_with_the_password_and_json(self):
        bageo = et.HttpBageo(self.url, "pw-test-123")
        status, body = bageo.call("list")
        self.assertEqual(status, 200)
        self.assertEqual(body["errands"][0]["id"], "e0123456789abcdef")
        status, _ = bageo.call("create", {"number": "+81 3 1234 5678", "task": TASKS[1]})
        self.assertEqual(status, 200)
        bageo.call("cancel", {"id": "e0123456789abcdef"})
        bageo.call("live", {"id": "e0123456789abcdef", "after": 3})
        paths = [(m, p) for m, p, _, _ in Handler.seen]
        self.assertEqual(paths, [
            ("GET", "/calls/api/errands"),
            ("POST", "/calls/api/errands"),
            ("POST", "/calls/api/errands/e0123456789abcdef/cancel"),
            ("GET", "/calls/api/errands/e0123456789abcdef/live?after=3"),
        ])
        self.assertEqual(json.loads(Handler.seen[1][3])["task"], TASKS[1])

    def test_a_wrong_password_and_phone_only_actions_are_errors(self):
        self.assertEqual(et.HttpBageo(self.url, "wrong").call("list")[0], 401)
        self.assertEqual(et.HttpBageo(self.url).call("enable"), (400, {"ok": False, "code": "phone_app_only", "error": "phone_app_only"}))
        with self.assertRaises(ValueError):
            et.HttpBageo(self.url).call("cancel", {"id": "../settings"})

    def test_nothing_listening_is_unreachable(self):
        port = self.server.server_address[1]
        self.server.shutdown()
        self.server.server_close()
        self.server = None
        with self.assertRaises(et.Unreachable):
            et.HttpBageo(f"http://127.0.0.1:{port}", timeout=2).call("list")


class Scripted:
    """A Bageo whose list answers come from `states`, one per read."""

    def __init__(self, states, create_status=200):
        self.states = list(states)
        self.create_status = create_status
        self.calls = []

    def call(self, action, payload=None):
        self.calls.append((action, payload))
        if action == "create":
            if self.create_status != 200:
                return self.create_status, {"ok": False, "code": "test_entry_off", "error": "test_entry_off"}
            return 200, {"ok": True, "errand": errand("queued")}
        if action == "list":
            e = self.states.pop(0) if len(self.states) > 1 else self.states[0]
            return 200, {"ok": True, "errands": [e]}
        if action == "cancel":
            return 200, {"ok": True, "errand": errand("cancelled")}
        raise AssertionError(action)


class Clock:
    def __init__(self):
        self.t = 0.0

    def now(self):
        return self.t

    def sleep(self, s):
        self.t += s


class RunTests(unittest.TestCase):
    def test_waits_until_the_errand_is_over(self):
        b = Scripted([errand("queued"), errand("dialing", call_code="dialing"), errand("on_call", call_code="answered"),
                      errand("done", call_code="answered", result={"outcome": "partial", "summary": "Sí abren el domingo"})])
        c = Clock()
        seen = []
        e = et.wait_for_end(b, "e0123456789abcdef", 60, 5, clock=c.now, sleep=c.sleep, progress=seen.append)
        self.assertEqual(e["status"], "done")
        self.assertEqual(seen, ["queued/", "dialing/dialing", "on_call/answered", "done/answered"])
        self.assertNotIn("live", [a for a, _ in b.calls], "waiting never tells the call the owner watches")

    def test_time_running_out_cancels_it(self):
        b = Scripted([errand("dialing", call_code="dialing")])
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            code = et.main(["--adb", "run", "--number", "+1 202 555 0100", "--task", TASKS[0], "--timeout", "0"], bageo=b)
        self.assertEqual(code, 2)
        self.assertEqual(b.calls[-1], ("cancel", {"id": "e0123456789abcdef"}))

    def test_a_refusal_is_reported_with_its_code(self):
        b = Scripted([errand("queued")], create_status=403)
        err = io.StringIO()
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
            code = et.main(["--adb", "run", "--number", "+1 202 555 0100", "--task", TASKS[2]], bageo=b)
        self.assertEqual(code, 1)
        self.assertIn("test_entry_off", err.getvalue())
        self.assertIn("--adb enable", err.getvalue())

    def test_refusals_say_what_to_do(self):
        for code, words in (("caller_not_allowed", "only root"), ("set_password", "set a console password"),
                            ("need_password", "BAGEO_PASSWORD"), ("unauthorized", "wrong console password")):
            b = Scripted([errand("queued")], create_status=403)
            b.call = lambda action, payload=None, code=code: (403, {"ok": False, "code": code, "error": code})
            err = io.StringIO()
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
                self.assertEqual(et.main(["list"], bageo=b), 1)
            self.assertIn(code, err.getvalue())
            self.assertIn(words, err.getvalue())
        self.assertIsNone(et.hint({"code": "bad_id"}))

    def test_the_summary_keeps_the_text_as_written(self):
        e = errand("done", call_code="answered", attempts=2, record_id="r-1", questions=[{"answer": "七點"}, {"answer": None}],
                   result={"outcome": "done", "summary": TASKS[2], "details": "", "follow_up": "Llamar el lunes", "unconfirmed": ["19:00"]})
        text = et.summary(e)
        self.assertIn("errand e0123456789abcdef: done (call_code answered, tries 2)", text)
        self.assertIn("summary: " + TASKS[2], text)
        self.assertIn("follow_up: Llamar el lunes", text)
        self.assertIn("unconfirmed: 19:00", text)
        self.assertIn("questions: 2 (1 answered)", text)
        self.assertNotIn("details:", text)

    def test_create_takes_the_console_fields(self):
        a = et.parser().parse_args(["create", "--number", "0223456789", "--task", "x", "--phone", "pixel-1", "--sub-id", "2",
                                    "--identity", "owner", "--at", "2026-12-15T19:00:00+08:00", "--redial", "--abroad-ok"])
        self.assertEqual(et.create_body(a), {"number": "0223456789", "task": "x", "serial": "pixel-1", "sub_id": 2, "identity": "owner",
                                             "scheduled_at": "2026-12-15T19:00:00+08:00", "redial": True, "abroad_ok": True})


if __name__ == "__main__":
    unittest.main()
