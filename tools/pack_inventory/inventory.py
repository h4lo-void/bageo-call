# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>
"""Writes docs/PACK_INVENTORY.md: the word lists of the agent that move into
the data pack (crates/agent/data/words), one row per constant.

Run from anywhere in the repository:  python3 tools/pack_inventory/inventory.py

What counts as a word list: a `const` or `static` (top level or inside a
function) in one of the modules below whose type, type aliases expanded, is
a list (`&[...]` or `[...; N]`) holding `str` or `char`, or names a struct or
enum of the agent that holds text. Numbers, times and limits stay in the
code, as do single strings, prompt text handles and values made at run time;
of the modules that move only some constants, those are named. Lists inside
`#[cfg(test)]` are test data and are counted apart (they stay). Reads the
files `git ls-files` lists; Python standard library only.
"""

import re
import subprocess
import sys
from pathlib import Path

SRC = "crates/agent/src"
OUT = "docs/PACK_INVENTORY.md"

# File -> P1 group (data plan, step P1).
GROUPS = {
    "closing.rs": 1,
    "preflight.rs": 2, "errands.rs": 2, "errand_plan.rs": 2, "appointments.rs": 2,
    "locale.rs": 3, "lang_lock.rs": 3, "dialect.rs": 3, "phone_region.rs": 3, "zh_tw.rs": 3, "extract.rs": 3,
    "gemini_live.rs": 4, "stall_review.rs": 4, "stall_script.rs": 4, "scenario.rs": 4,
    "urgency.rs": 5, "urgent_call.rs": 5, "end_call.rs": 5, "summary.rs": 5, "place_habits.rs": 5, "prompts.rs": 5,
    "scam_db.rs": 6,
}
GROUP_MARK = {1: "①", 2: "②", 3: "③", 4: "④", 5: "⑤", 6: "⑥"}
# Modules of which only these constants move.
ONLY = {"place_habits.rs": {"OWNER_ID_WORDS"}, "prompts.rs": {"ZH_CN_SWAPS"}}
# Constants that stay: tool protocol codes.
KEEP = {("end_call.rs", "REASONS")}

DECL = re.compile(r"\b(?:pub(?:\([^)]*\))?\s+)?(const|static)\s+(?:mut\s+)?([A-Z][A-Z0-9_]*)\s*:")
TEXT = re.compile(r"\bstr\b|\bchar\b")


def mask(src):
    """`src` with comments and the insides of string and char literals blanked
    (same length), so brackets, commas and keywords can be found."""
    out = list(src)
    i, n = 0, len(src)

    def blank(a, b):
        for k in range(a, b):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = src[i]
        prev_ident = i > 0 and (src[i - 1].isalnum() or src[i - 1] == "_")
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)
            i = j
        elif src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif c in "rb" and not prev_ident and re.match(r"(?:br|rb|r)#*\"", src[i:i + 300]):
            m = re.match(r"(?:br|rb|r)(#*)\"", src[i:i + 300])
            hashes = m.group(1)
            start = i + m.end()
            end = src.find("\"" + hashes, start)
            end = n if end < 0 else end
            blank(start, end)
            i = end + 1 + len(hashes)
        elif c == "\"":
            j = i + 1
            while j < n and src[j] != "\"":
                j += 2 if src[j] == "\\" else 1
            blank(i + 1, j)
            i = j + 1
        elif c == "'":
            # A char literal ('x', '\n', '\'', '\u{..}') or a lifetime ('a).
            if i + 1 < n and src[i + 1] == "\\":
                j = src.find("'", i + 3)
                blank(i + 1, j)
                i = j + 1
            elif i + 2 < n and src[i + 2] == "'":
                blank(i + 1, i + 2)
                i += 3
            else:
                i += 1
        else:
            i += 1
    return "".join(out)


def matching(m, i):
    """Index of the bracket closing the one at `i` in masked text `m`."""
    pairs = {"(": ")", "[": "]", "{": "}"}
    stack = []
    for j in range(i, len(m)):
        ch = m[j]
        if ch in pairs:
            stack.append(pairs[ch])
        elif ch in ")]}":
            if not stack or stack.pop() != ch:
                raise ValueError("unbalanced at %d" % j)
            if not stack:
                return j
    raise ValueError("unclosed at %d" % i)


def top_level(m, a, b, sep):
    """Positions of `sep` in m[a:b] outside brackets and generics, stopping
    at a bracket that closes one opened before `a`."""
    depth, angle, out = 0, 0, []
    for j in range(a, b):
        ch = m[j]
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            if depth == 0:
                break
            depth -= 1
        elif ch == "<":
            angle += 1
        elif ch == ">" and angle and m[j - 1] != "-":
            angle -= 1
        elif ch == sep and depth == 0 and angle == 0:
            out.append(j)
    return out


def count_items(m, a, b):
    """Elements of the list literal m[a:b] (`&[..]` or `[..]`); None for
    anything else (`[x; N]`, a function call)."""
    j = a
    while j < b and m[j].isspace():
        j += 1
    if j < b and m[j] == "&":
        j += 1
        while j < b and m[j].isspace():
            j += 1
    if j >= b or m[j] != "[":
        return None
    close = matching(m, j)
    if m[close + 1:b].strip():
        return None
    inner_a, inner_b = j + 1, close
    if not m[inner_a:inner_b].strip():
        return 0
    if top_level(m, inner_a, inner_b, ";"):
        return None
    commas = top_level(m, inner_a, inner_b, ",")
    tail = m[(commas[-1] + 1 if commas else inner_a):inner_b].strip()
    return len(commas) + (1 if tail else 0)


def body_end(m, after):
    """From `after`, the `{` that opens a body and its `}`; None when a `;`
    ends the item first. Brackets are skipped."""
    j, n = after, len(m)
    while j < n:
        ch = m[j]
        if ch == "{":
            return j, matching(m, j)
        if ch == ";":
            return None
        if ch in "([":
            j = matching(m, j) + 1
            continue
        j += 1
    return None


def cfg_test_ranges(m):
    """(start, end) of items under a `#[cfg(..)]` that holds `test` (not `not(test)`)."""
    ranges = []
    for at in re.finditer(r"#\[cfg\(", m):
        close = matching(m, at.start() + 1)
        cond = m[at.end():close]
        if not re.search(r"\btest\b", cond) or re.search(r"not\(\s*test\s*\)", cond):
            continue
        j = close + 1
        while True:
            k = re.match(r"\s*#\[", m[j:])
            if not k:
                break
            j = matching(m, j + k.end() - 1) + 1
        if re.match(r"\s*(pub(\([^)]*\))?\s+)?(const|static)\b", m[j:]):
            semi = top_level(m, j, len(m), ";")
            end = semi[0] if semi else len(m)
        else:
            body = body_end(m, j)
            end = body[1] if body else m.find(";", j)
        ranges.append((at.start(), end))
    return ranges


def fn_bodies(m):
    """(name, start, end) of every fn body."""
    out = []
    for f in re.finditer(r"\bfn\s+([a-z_][a-z0-9_]*)", m):
        p = m.find("(", f.end())
        if p < 0:
            continue
        try:
            body = body_end(m, matching(m, p) + 1)
        except ValueError:
            continue
        if body:
            out.append((f.group(1), body[0], body[1]))
    return out


def aliases(files):
    """`type Name = ...;` of the agent (no generic aliases): name -> type."""
    out = {}
    for path in files:
        m = mask(Path(path).read_text(encoding="utf-8"))
        src = Path(path).read_text(encoding="utf-8")
        for d in re.finditer(r"\btype\s+([A-Z][A-Za-z0-9_]*)\s*=", m):
            end = top_level(m, d.end(), len(m), ";")
            if end:
                out[d.group(1)] = " ".join(src[d.end():end[0]].split())
    return out


def expand(ty, alias):
    for _ in range(4):
        new = re.sub(r"\b[A-Z][A-Za-z0-9_]*\b", lambda w: "(%s)" % alias[w.group(0)] if w.group(0) in alias else w.group(0), ty)
        if new == ty:
            break
        ty = new
    return ty


# Prompt text handles: they move with the prompts, not as word lists.
NOT_WORDS = {"Text"}
# Values made at run time, not data written in the code.
COMPUTED = re.compile(r"^\s*(?:std::sync::|::std::sync::)?(LazyLock|OnceLock|Mutex|RwLock|Atomic\w*|Cell|RefCell|thread_local)\b")


def text_types(files, alias):
    """Names of the agent's structs and enums that hold text (directly, through
    a type alias, or through another such type)."""
    bodies = {}
    for path in files:
        m = mask(Path(path).read_text(encoding="utf-8"))
        for d in re.finditer(r"\b(struct|enum)\s+([A-Z][A-Za-z0-9_]*)", m):
            j = d.end()
            while j < len(m) and m[j] not in "{(;":
                j += 1
            if j >= len(m) or m[j] == ";":
                continue
            try:
                body = m[j:matching(m, j) + 1]
            except ValueError:
                continue
            bodies[d.group(2)] = bodies.get(d.group(2), "") + " " + expand(body, alias)
    texty = {k for k, b in bodies.items() if TEXT.search(b)} - NOT_WORDS
    while True:
        more = {k for k, b in bodies.items() if k not in texty and k not in NOT_WORDS
                and set(re.findall(r"\b[A-Z][A-Za-z0-9_]*\b", b)) & texty}
        if not more:
            return texty
        texty |= more


def defined_in(files, root):
    """Struct / enum name -> the files (under crates/agent/src) that define it."""
    out = {}
    for path in files:
        m = mask(Path(path).read_text(encoding="utf-8"))
        rel = Path(path).relative_to(root).as_posix()[len(SRC) + 1:]
        for d in re.finditer(r"\b(?:struct|enum)\s+([A-Z][A-Za-z0-9_]*)", m):
            out.setdefault(d.group(1), set()).add(rel)
    return out


def scan(path, name, texty, alias):
    src = Path(path).read_text(encoding="utf-8")
    m = mask(src)
    tests = cfg_test_ranges(m)
    fns = fn_bodies(m)
    rows = []
    for d in DECL.finditer(m):
        before = m[:d.start()].rstrip()
        if before and before[-1] not in ";{}]":
            continue  # `<const N: usize>`, `impl const`, ...
        const = d.group(2)
        a = d.end()
        eq = top_level(m, a, len(m), "=")
        if not eq or "{" in m[a:eq[0]] or "}" in m[a:eq[0]]:
            continue
        eq = eq[0]
        ty = " ".join(src[a:eq].split())
        if COMPUTED.match(ty):
            continue
        full = expand(ty, alias)
        # Type names (an array length like `[&str; COUNT]` is a constant, not a type).
        names = {n for n in re.findall(r"\b[A-Z][A-Za-z0-9_]*\b", full) if not re.fullmatch(r"[A-Z0-9_]+", n)}
        if names & NOT_WORDS:
            continue
        end = top_level(m, eq + 1, len(m), ";")
        if not end:
            continue
        # A single string of letters of other scripts is a set of characters (`.contains(c)`).
        chars = None
        if re.fullmatch(r"&\s*(?:'static\s+)?str", ty):
            lit = src[eq + 1:end[0]].strip()
            if lit.startswith("\"") and lit.endswith("\"") and any(ord(c) > 127 for c in lit):
                chars = len(lit) - 2
        if chars is None and not (("[" in full and TEXT.search(full)) or names & texty):
            continue
        if name in ONLY and const not in ONLY[name]:
            continue
        if (name, const) in KEEP:
            continue
        inside = [f for f in fns if f[1] < d.start() < f[2]]
        fn = max(inside, key=lambda f: f[1])[0] if inside else ""
        rows.append({
            "file": name,
            "line": src.count("\n", 0, d.start()) + 1,
            "name": const,
            "fn": fn,
            "type": ty,
            # Names types of the agent (struct, enum): each needs FromWord / ToWord first.
            "struct": bool(names),
            "needs": sorted(names),
            "items": count_items(m, eq + 1, end[0]),
            "chars": chars,
            "test": any(s <= d.start() <= e for s, e in tests),
            "group": GROUPS[name],
        })
    return rows


def esc(s):
    return s.replace("|", "\\|")


def main():
    root = Path(subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip())
    files = subprocess.check_output(["git", "ls-files", SRC], cwd=root, text=True).split()
    rs_files = [root / f for f in files if f.endswith(".rs")]
    alias = aliases(rs_files)
    texty = text_types(rs_files, alias)
    homes = defined_in(rs_files, root)
    readers = set()
    for p in rs_files:
        readers |= set(re.findall(r"impl\s+(?:crate::core_pack::)?FromWord\s+for\s+([A-Z][A-Za-z0-9_]*)\b", p.read_text(encoding="utf-8")))
    rows = []
    for f in sorted(files):
        p = Path(f)
        if p.parent.as_posix() == SRC and p.name in GROUPS:
            rows.extend(scan(root / f, p.name, texty, alias))
    moving = [r for r in rows if not r["test"]]
    staying = [r for r in rows if r["test"]]
    out = []
    w = out.append
    w("# Pack inventory: word lists that move into the data pack")
    w("")
    w("Generated by `python3 tools/pack_inventory/inventory.py`. Do not edit by hand: run it again after lists move.")
    w("")
    w("Every `const` / `static` holding text in the agent modules whose word lists move into")
    w("`crates/agent/data/words` (`docs/PACK_SCHEMA.md`): a list (`&[..]`, `[..; N]`, also through a type alias)")
    w("of `str` / `char`, a value of a struct or enum of the agent that holds text, or a single string with")
    w("letters outside ASCII (a set of characters the code tests with `.contains(c)`). Other single strings, numbers,")
    w("times, limits, prompt text handles (`prompt_book::Text`, they move with the prompts), values made at run")
    w("time (`LazyLock`, ...) and tool protocol codes (`end_call::REASONS`) stay in the code; of `place_habits`")
    w("and `prompts` only `OWNER_ID_WORDS` and")
    w("`ZH_CN_SWAPS` move. Each list moves in its P1 group (①-⑥) with the exporter and a test that the pack")
    w("reads the same as the constant (`crates/agent/src/core_pack.rs`). A list that has moved is no longer a")
    w("constant and drops out of this file; `closing/ID_SEE_YOU` moved first. The scan goes by type, so a list")
    w("of codes (ids the program or a tool reads, not words people say) can be listed here too: its P1 group")
    w("checks each list and leaves such a list in the code.")
    w("")
    w("Columns: file, line, name (`fn::NAME` for one inside a function), type as written, items (top-level")
    w("elements; `N chars` for a string; `-` when not a literal list), inside `#[cfg(test)]`, P1 group, struct")
    w("type (yes: the type names structs or enums of the agent), and those types: each needs `FromWord` and")
    w("`ToWord` before the list moves (`docs/PACK_SCHEMA.md`, \"Moving a list of the agent's own types\").")
    w("")
    w("## Summary")
    w("")
    w("| Group | Modules | Lists | Items | Struct type |")
    w("|---|---|---:|---:|---:|")
    for g in range(1, 7):
        rs = [r for r in moving if r["group"] == g]
        mods = sorted({r["file"][:-3] for r in rs})
        w("| %s | %s | %d | %d | %d |" % (GROUP_MARK[g], ", ".join(mods), len(rs), sum(r["items"] or 0 for r in rs),
                                         sum(1 for r in rs if r["struct"])))
    w("| all | | %d | %d | %d |" % (len(moving), sum(r["items"] or 0 for r in moving), sum(1 for r in moving if r["struct"])))
    w("")
    w("## Types the lists need read")
    w("")
    w("`FromWord` / `ToWord` of a type go in the module that defines it. A type used by lists of several groups")
    w("is done once, by the group that owns its module (or the first group to need it, in a PR of its own), and the")
    w("other groups build on that.")
    w("")
    w("| Type | Defined in | Lists | Used by groups | FromWord already |")
    w("|---|---|---:|---|---|")
    for t in sorted({n for r in moving for n in r["needs"]}):
        rs = [r for r in moving if t in r["needs"]]
        groups = "".join(GROUP_MARK[g] for g in sorted({r["group"] for r in rs}))
        # Where a name is defined in several modules, the ones holding its lists.
        home = homes.get(t, {"?"})
        home = (home & {r["file"] for r in rs}) or home
        w("| `%s` | %s | %d | %s | %s |" % (t, ", ".join(sorted(home)), len(rs), groups, "yes" if t in readers else "no"))
    w("")
    w("## Lists that move")
    w("")
    w("| File | Line | Name | Type | Items | cfg(test) | Group | Struct type | Types to read |")
    w("|---|---:|---|---|---:|---|---|---|---|")
    for r in moving:
        name = ("%s::%s" % (r["fn"], r["name"])) if r["fn"] else r["name"]
        if r["chars"] is not None:
            items = "%d chars" % r["chars"]
        else:
            items = "-" if r["items"] is None else r["items"]
        w("| %s | %d | `%s` | `%s` | %s | no | %s | %s | %s |" % (
            r["file"], r["line"], name, esc(r["type"]), items, GROUP_MARK[r["group"]], "yes" if r["struct"] else "no",
            ", ".join("`%s`" % n for n in r["needs"])))
    w("")
    w("## Test data (stays in the code)")
    w("")
    w("Lists inside `#[cfg(test)]` in the same modules: test sentences and expected results.")
    w("")
    w("| File | Lists | Items | cfg(test) |")
    w("|---|---:|---:|---|")
    for f in sorted({r["file"] for r in staying}):
        rs = [r for r in staying if r["file"] == f]
        w("| %s | %d | %d | yes |" % (f, len(rs), sum(r["items"] or 0 for r in rs)))
    w("")
    with open(root / OUT, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(out))
    print("wrote %s: %d lists to move, %d test lists" % (OUT, len(moving), len(staying)))


if __name__ == "__main__":
    sys.exit(main())
