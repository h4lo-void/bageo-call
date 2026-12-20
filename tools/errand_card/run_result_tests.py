#!/usr/bin/env python3
"""Headless Chrome tests for the errand progress line and result table.

Same page build as run_card_tests.py, with result_cases.js instead of cases.js.
Does not edit that runner or cases.js.

    python3 tools/errand_card/run_result_tests.py
"""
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
    with open(os.path.join(HERE, "result_cases.js"), encoding="utf-8") as f:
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
    with open(target, "w", encoding="utf-8", newline="\n") as f:
        f.write(page)
    return target


def main():
    chrome = os.environ.get("CHROME", MAC_CHROME)
    if len(sys.argv) > 1 and sys.argv[1] == "--chrome" and len(sys.argv) > 2:
        chrome = sys.argv[2]
    work = tempfile.mkdtemp(prefix="errand-result-")
    try:
        target = build(os.path.join(STATIC, "calls.html"), work)
        cmd = [
            chrome, "--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
            "--disable-extensions", "--user-data-dir=" + os.path.join(work, "profile"),
            "--virtual-time-budget=600000", "--dump-dom", "file://" + target,
        ]
        res = subprocess.run(cmd, capture_output=True, text=True, timeout=300)
        m = re.search(r'<pre id="cardTestOut">(.*?)</pre>', res.stdout, re.S)
        if not m:
            print("no test output; chrome exit", res.returncode)
            print((res.stderr or "")[-2000:])
            return 2
        text = html.unescape(m.group(1)).strip()
        print(text)
        lines = text.splitlines()
        done = [line for line in lines if line.startswith("DONE ")]
        if not done or any(line.startswith("FAIL") for line in lines):
            return 1
        return 0
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
