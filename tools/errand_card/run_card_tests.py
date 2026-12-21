#!/usr/bin/env python3
"""Headless Chrome tests for the errand card before dialing.

The same cases run on the computer page and the phone page. A case that cannot
apply to the phone page is printed as "SKIP <case> :: <why>" and is not a failure.

Run from the repository root (needs python3 and Google Chrome, nothing else):

    python3 tools/errand_card/run_card_tests.py
    python3 tools/errand_card/run_card_tests.py --page crates/agent/static/standalone.html
    python3 tools/errand_card/run_card_tests.py --chrome /path/to/chrome --keep

The console page is built the way the agent serves it (English and Traditional
Chinese in the i18n-boot block), with a fake API inside the page: no network,
no keys, no calls. cases.js drives the form and checks every request the page
sends. Each line printed is "ok <case>" or "FAIL <case> :: <detail>"; the exit
code is 0 only when every case passed.
"""
import argparse
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
STATIC = os.path.join(ROOT, "crates", "agent", "static")
CODES = ["en", "zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt"]
MAC_CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"


def strings(code):
    with open(os.path.join(STATIC, "i18n", code + ".json"), encoding="utf-8") as f:
        return json.load(f)["strings"]


def safe_json(value):
    return json.dumps(value, ensure_ascii=False).replace("<", "\\u003c")


def build(page_path, out_dir):
    with open(page_path, encoding="utf-8") as f:
        page = f.read()
    boot = {"lang": "en", "langs": CODES, "strings": {"en": strings("en"), "zh-TW": strings("zh-TW")}}
    if "__I18N_BOOT__" not in page:
        sys.exit("no __I18N_BOOT__ marker in " + page_path)
    page = page.replace("__I18N_BOOT__", safe_json(boot), 1)
    with open(os.path.join(HERE, "fake_api.js"), encoding="utf-8") as f:
        fake = f.read().replace("__I18N_ALL__", safe_json({c: strings(c) for c in CODES}))
    with open(os.path.join(HERE, "cases.js"), encoding="utf-8") as f:
        cases = f.read()
    marker = '<script id="i18n-boot"'
    if marker not in page or "</body>" not in page:
        sys.exit("unexpected page layout")
    page = page.replace(marker, "<script>\n" + fake + "\n</script>\n" + marker, 1)
    at = page.rindex("</body>")
    page = page[:at] + "<script>\n" + cases + "\n</script>\n" + page[at:]
    calls = os.path.join(out_dir, "calls")
    os.makedirs(calls, exist_ok=True)
    target = os.path.join(calls, "index.html")
    with open(target, "w", encoding="utf-8") as f:
        f.write(page)
    return target


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--page", default=os.path.join(STATIC, "calls.html"))
    ap.add_argument("--chrome", default=os.environ.get("CHROME", MAC_CHROME))
    ap.add_argument("--budget", type=int, default=600000, help="virtual time in ms")
    ap.add_argument("--keep", action="store_true", help="keep the built page and the profile")
    args = ap.parse_args()
    work = tempfile.mkdtemp(prefix="errand-card-")
    try:
        target = build(args.page, work)
        cmd = [
            args.chrome, "--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
            "--disable-extensions", "--user-data-dir=" + os.path.join(work, "profile"),
            "--virtual-time-budget=" + str(args.budget), "--dump-dom", "file://" + target,
        ]
        res = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
        m = re.search(r'<pre id="cardTestOut">(.*?)</pre>', res.stdout, re.S)
        if not m:
            print("no test output; chrome exit", res.returncode)
            print(res.stderr[-2000:])
            return 2
        text = html.unescape(m.group(1)).strip()
        print(text)
        lines = text.splitlines()
        done = [l for l in lines if l.startswith("DONE ")]
        if not done or any(l.startswith("FAIL") for l in lines):
            return 1
        return 0
    finally:
        if args.keep:
            print("kept", work)
        else:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
