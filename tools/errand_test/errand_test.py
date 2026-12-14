# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

"""Make, read and cancel Bageo AI errands from a script, for tests.

Two ways in, same commands:

  * a computer running Bageo: the console API (`--url`, default
    http://127.0.0.1:8787). Set a console password in Bageo first: without one
    the API refuses every request (403 set_password on that computer,
    need_password from another). Put it in the BAGEO_PASSWORD environment
    variable or a file given with --password-file.
  * the phone app (standalone): `--adb`, through
    `adb shell su -c 'content call …'` to the app's errand test entry. Only root
    can use it (allow root for the shell in the root manager, e.g. KernelSU;
    adb's shell alone is refused), only while USB or wireless debugging is on,
    and only after `enable` (it turns itself off after an hour, and when the app
    or the phone restarts).

  errand_test.py --adb enable
  errand_test.py --adb run --number "+1 202 555 0100" --task "Ask if they are open on Sunday"
  errand_test.py --url http://127.0.0.1:8787 list
  errand_test.py --adb cancel e0123456789abcdef
  errand_test.py --adb disable

`run` makes the errand, waits until it is over (cancelling it when --timeout
runs out, unless --keep) and prints a summary. Exit codes: 0 it ended (read the
summary for how), 1 Bageo said no (the code is printed), 2 timed out, 3 could not
reach Bageo or bad usage.

Standard library only. A real number is really dialed: use test numbers only.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import re
import shlex
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from typing import Any, Callable, Optional

DEFAULT_URL = "http://127.0.0.1:8787"
DEFAULT_PACKAGE = "com.pixelcallai.streamer"
FINAL = ("done", "no_answer", "failed", "cancelled")
ID_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")
PHONE_ONLY = ("enable", "disable", "status")


class Unreachable(Exception):
    """Bageo could not be reached, or its answer could not be read."""


def check_id(errand_id: str) -> str:
    if not ID_RE.match(errand_id or ""):
        raise ValueError(f"not an errand id: {errand_id!r}")
    return errand_id


class HttpBageo:
    """The console API of a computer running Bageo."""

    def __init__(self, base_url: str, password: str = "", timeout: float = 30.0):
        self.base = base_url.rstrip("/")
        self.password = password
        self.timeout = timeout

    def _request(self, method: str, path: str, body: Optional[dict] = None) -> tuple[int, Any]:
        data = None
        headers = {"Accept": "application/json"}
        if body is not None:
            data = json.dumps(body, ensure_ascii=False).encode("utf-8")
            headers["Content-Type"] = "application/json"
        if self.password:
            headers["Authorization"] = "Bearer " + self.password
        req = urllib.request.Request(self.base + path, data=data, method=method, headers=headers)
        try:
            with urllib.request.urlopen(req, timeout=self.timeout) as res:
                status, raw = res.status, res.read()
        except urllib.error.HTTPError as e:
            status, raw = e.code, e.read()
        except (urllib.error.URLError, OSError) as e:
            raise Unreachable(f"{self.base}: {getattr(e, 'reason', e)}") from None
        try:
            return status, json.loads(raw.decode("utf-8"))
        except ValueError:
            return status, raw.decode("utf-8", "replace")

    def call(self, action: str, payload: Optional[dict] = None) -> tuple[int, Any]:
        payload = dict(payload or {})
        if action in PHONE_ONLY:
            return 400, {"ok": False, "code": "phone_app_only", "error": "phone_app_only"}
        if action == "list":
            return self._request("GET", "/calls/api/errands")
        if action == "create":
            return self._request("POST", "/calls/api/errands", payload)
        errand_id = urllib.parse.quote(check_id(str(payload.pop("id", ""))), safe="")
        if action == "live":
            after = int(payload.get("after") or 0)
            return self._request("GET", f"/calls/api/errands/{errand_id}/live?after={after}")
        if action == "cancel":
            return self._request("POST", f"/calls/api/errands/{errand_id}/cancel", {})
        if action == "say":
            return self._request("POST", f"/calls/api/errands/{errand_id}/say", payload)
        raise ValueError(f"unknown action {action!r}")


RESULT_PREFIX = "Result: Bundle[{json="


def parse_content_call(out: str) -> tuple[int, Any]:
    """The answer printed by `content call`: one Bundle value, `json`."""
    for line in out.splitlines():
        line = line.strip()
        if line.startswith(RESULT_PREFIX) and line.endswith("}]"):
            try:
                answer = json.loads(line[len(RESULT_PREFIX):-2])
                return int(answer["status"]), answer.get("body")
            except (ValueError, KeyError, TypeError):
                break
    text = " ".join(out.split())[:300]
    raise Unreachable(f"no answer from the phone app's errand test entry: {text or 'nothing printed'}")


class AdbBageo:
    """The phone app's errand test entry, through `adb shell su -c 'content call …'`
    (the entry takes only root)."""

    def __init__(
        self,
        adb: str = "adb",
        device: str = "",
        package: str = DEFAULT_PACKAGE,
        run: Callable[..., subprocess.CompletedProcess] = subprocess.run,
        timeout: float = 60.0,
    ):
        self.adb, self.device, self.package, self._run, self.timeout = adb, device, package, run, timeout

    def command(self, action: str, payload: Optional[dict] = None) -> list[str]:
        """The adb command line for one action. A JSON argument goes as base64,
        so neither shell quoting nor any language's text can change it."""
        remote = ["content", "call", "--uri", f"content://{self.package}.errand-test", "--method", action]
        payload = dict(payload or {})
        if action in ("live", "cancel", "say"):
            check_id(str(payload.get("id", "")))
        if payload:
            raw = json.dumps(payload, ensure_ascii=False).encode("utf-8")
            remote += ["--arg", "b64:" + base64.b64encode(raw).decode("ascii")]
        cmd = [self.adb]
        if self.device:
            cmd += ["-s", self.device]
        line = " ".join(shlex.quote(p) for p in remote)
        return cmd + ["shell", "su -c " + shlex.quote(line)]

    def call(self, action: str, payload: Optional[dict] = None) -> tuple[int, Any]:
        cmd = self.command(action, payload)
        try:
            done = self._run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=self.timeout)
        except (OSError, subprocess.TimeoutExpired) as e:
            raise Unreachable(f"adb: {e}") from None
        return parse_content_call((done.stdout or "") + "\n" + (done.stderr or ""))


def error_code(body: Any) -> str:
    if isinstance(body, dict):
        return str(body.get("code") or body.get("error") or "error")
    return "error"


HINTS = {
    "test_entry_off": "turn it on first: errand_test.py --adb enable",
    "caller_not_allowed": "the entry takes only root: allow root for the shell on the phone (e.g. in KernelSU)",
    "set_password": "set a console password in Bageo on the computer first, then pass it in BAGEO_PASSWORD or --password-file",
    "need_password": "give the console password in BAGEO_PASSWORD or --password-file",
    "unauthorized": "wrong console password (BAGEO_PASSWORD or --password-file)",
}


def hint(body: Any) -> Optional[str]:
    """What to do about a refusal, when there is something to do."""
    return HINTS.get(error_code(body))


def find_errand(listing: Any, errand_id: str) -> Optional[dict]:
    if isinstance(listing, dict):
        for e in listing.get("errands") or []:
            if isinstance(e, dict) and e.get("id") == errand_id:
                return e
    return None


def summary(e: dict) -> str:
    """A few lines on how an errand went (its text as Bageo wrote it)."""
    lines = [
        f"errand {e.get('id', '')}: {e.get('status', '')}"
        f" (call_code {e.get('call_code') or '-'}, tries {e.get('attempts', 0)})",
    ]
    result = e.get("result") or {}
    for key in ("outcome", "summary", "details", "follow_up"):
        value = str(result.get(key) or "").strip()
        if value:
            lines.append(f"{key}: {value}")
    for item in result.get("unconfirmed") or []:
        lines.append(f"unconfirmed: {item}")
    questions = e.get("questions") or []
    if questions:
        answered = sum(1 for q in questions if isinstance(q, dict) and q.get("answer") is not None)
        lines.append(f"questions: {len(questions)} ({answered} answered)")
    if e.get("record_id"):
        lines.append(f"record: {e['record_id']}")
    return "\n".join(lines)


def wait_for_end(
    bageo: Any,
    errand_id: str,
    timeout: float,
    interval: float,
    clock: Callable[[], float] = time.monotonic,
    sleep: Callable[[float], None] = time.sleep,
    progress: Callable[[str], None] = lambda s: None,
) -> Optional[dict]:
    """Reads the list until the errand is over. None: `timeout` ran out first.
    Reads the list, not the live view: reading that tells the call the owner is watching."""
    deadline = clock() + timeout
    last = ""
    while True:
        status, body = bageo.call("list")
        if status != 200:
            raise Unreachable(f"list: HTTP {status} {error_code(body)}")
        e = find_errand(body, errand_id)
        if e is None:
            raise Unreachable(f"errand {errand_id} is not in the list")
        now = f"{e.get('status')}/{e.get('call_code')}"
        if now != last:
            progress(now)
            last = now
        if e.get("status") in FINAL:
            return e
        if clock() >= deadline:
            return None
        sleep(interval)


def create_body(a: argparse.Namespace) -> dict:
    body: dict = {"number": a.number, "task": a.task}
    if a.name:
        body["name"] = a.name
    if a.phone:
        body["serial"] = a.phone
    if a.sub_id is not None:
        body["sub_id"] = a.sub_id
    if a.identity:
        body["identity"] = a.identity
    if a.at:
        body["scheduled_at"] = a.at
    if a.redial:
        body["redial"] = True
    if a.abroad_ok:
        body["abroad_ok"] = True
    return body


def read_password(a: argparse.Namespace) -> str:
    if a.password_file:
        with open(a.password_file, encoding="utf-8") as f:
            return f.read().strip()
    return os.environ.get("BAGEO_PASSWORD", "").strip()


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="Bageo AI errands from a script, for tests.")
    way = p.add_mutually_exclusive_group()
    way.add_argument("--url", default=None, help=f"Bageo on a computer (default {DEFAULT_URL})")
    way.add_argument("--adb", action="store_true", help="the phone app, through adb")
    p.add_argument("--device", default=os.environ.get("ANDROID_SERIAL", ""), help="adb serial (with several phones)")
    p.add_argument("--adb-path", default="adb")
    p.add_argument("--package", default=DEFAULT_PACKAGE)
    p.add_argument("--password-file", default="", help="file holding the console password (else BAGEO_PASSWORD)")
    sub = p.add_subparsers(dest="cmd", required=True)
    for name, text in (("enable", "turn the phone app's entry on (an hour)"), ("disable", "turn it off"), ("status", "is it on")):
        sub.add_parser(name, help=text)
    sub.add_parser("list", help="all errands")
    for name in ("show", "cancel"):
        sub.add_parser(name).add_argument("id")
    live = sub.add_parser("live", help="the call's lines and a waiting question (tells the call the owner is watching)")
    live.add_argument("id")
    live.add_argument("--after", type=int, default=0)
    say = sub.add_parser("say", help="answer or tell the AI during the call")
    say.add_argument("id")
    say.add_argument("text")
    say.add_argument("--question", default="", help="the question id being answered")
    for name in ("create", "run"):
        c = sub.add_parser(name)
        c.add_argument("--number", required=True)
        c.add_argument("--task", required=True)
        c.add_argument("--name", default="")
        c.add_argument("--phone", default="", help="phone serial, or serial:sub_id")
        c.add_argument("--sub-id", type=int, default=None)
        c.add_argument("--identity", choices=("assistant", "owner"), default="")
        c.add_argument("--at", default="", help="dial later: local time with offset, e.g. 2026-12-15T19:00:00+08:00")
        c.add_argument("--redial", action="store_true", help="redial until answered")
        c.add_argument("--abroad-ok", action="store_true")
        if name == "run":
            c.add_argument("--timeout", type=float, default=900.0, help="seconds to wait (default 900)")
            c.add_argument("--interval", type=float, default=5.0)
            c.add_argument("--keep", action="store_true", help="do not cancel it when the time runs out")
    return p


def print_json(v: Any) -> None:
    print(json.dumps(v, ensure_ascii=False, indent=2))


def main(argv: Optional[list[str]] = None, bageo: Any = None) -> int:
    a = parser().parse_args(argv)
    if bageo is None:
        if a.adb:
            bageo = AdbBageo(a.adb_path, a.device, a.package)
        else:
            bageo = HttpBageo(a.url or DEFAULT_URL, read_password(a))
    try:
        if a.cmd == "run":
            return run(bageo, a)
        payload: Optional[dict] = None
        action = a.cmd
        if a.cmd == "create":
            payload = create_body(a)
        elif a.cmd == "show":
            action = "list"
        elif a.cmd in ("cancel",):
            payload = {"id": check_id(a.id)}
        elif a.cmd == "live":
            payload = {"id": check_id(a.id), "after": a.after}
        elif a.cmd == "say":
            payload = {"id": check_id(a.id), "text": a.text}
            if a.question:
                payload["question_id"] = a.question
        status, body = bageo.call(action, payload)
        if a.cmd == "show" and status == 200:
            e = find_errand(body, a.id)
            if e is None:
                print(f"not_found: {a.id}", file=sys.stderr)
                return 1
            print(summary(e))
            return 0
        print_json(body)
        if status != 200:
            print(f"HTTP {status}: {error_code(body)}", file=sys.stderr)
            if hint(body):
                print(hint(body), file=sys.stderr)
            return 1
        return 0
    except ValueError as e:
        print(str(e), file=sys.stderr)
        return 3
    except Unreachable as e:
        print(str(e), file=sys.stderr)
        return 3


def run(bageo: Any, a: argparse.Namespace) -> int:
    status, body = bageo.call("create", create_body(a))
    if status != 200 or not isinstance(body, dict) or not isinstance(body.get("errand"), dict):
        print_json(body)
        print(f"HTTP {status}: {error_code(body)}", file=sys.stderr)
        if hint(body):
            print(hint(body), file=sys.stderr)
        return 1
    errand_id = body["errand"]["id"]
    print(f"errand {errand_id} made", flush=True)
    e = wait_for_end(bageo, errand_id, a.timeout, a.interval, progress=lambda s: print(f"  {s}", flush=True))
    if e is None:
        if not a.keep:
            bageo.call("cancel", {"id": errand_id})
            print(f"timed out after {a.timeout:.0f} s: cancelled", file=sys.stderr)
        else:
            print(f"timed out after {a.timeout:.0f} s: left running", file=sys.stderr)
        return 2
    print(summary(e))
    return 0


if __name__ == "__main__":
    sys.exit(main())
