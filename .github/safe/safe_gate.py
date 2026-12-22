#!/usr/bin/env python3
"""Safe gate: reads the difference between 2 commits and refuses 14 kinds of bad change. Standard library only. Runs no code of the change.
Use: python3 -I safe_gate.py BASE HEAD [--dir REPO]. Exit 0 pass, 1 refused, 2 could not read. GATE_ALLOW="G07,G09" lets named rules through; only the owner sets it, as a repository variable."""
import os, re, subprocess, sys
CODE = (".js", ".mjs", ".cjs", ".jsx", ".ts", ".tsx", ".py", ".rs", ".swift", ".sh", ".gs")
TEST = re.compile(r"(^|/)(tests?|__tests__|benches|examples|fixtures)/|(^|/)test_|_test\.|\.test\.|\.spec\.")
LOCK = re.compile(r"(^|/)(package-lock\.json|Cargo\.lock|uv\.lock|poetry\.lock|pnpm-lock\.yaml|yarn\.lock|bun\.lockb?)$")
SECRET = re.compile(r"sk-ant-[\w-]{20,}|sk_live_\w{16,}|rk_live_\w{16,}|whsec_\w{24,}|gh[pousr]_\w{36}|github_pat_\w{50,}|AKIA[0-9A-Z]{16}|AIza[\w-]{35}|xox[bap]-[\w-]{20,}|-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----")
HIDDEN = re.compile("[\u200b\u200e\u200f\u202a-\u202e\u2060\u2066-\u2069]")
SKIP = re.compile(r"\b(?:it|test|describe)\.(?:skip|only|todo)\(|\bx(?:it|describe)\(|pytest\.mark\.(?:skip|xfail)|#\[ignore|unittest\.skip")
TESTS = re.compile(r"^\s*(?:it|test)\(|^\s*(?:async )?def test_|#\[(?:tokio::)?test\]|^\s*#\[wasm_bindgen_test", re.M)
def git(d, *a):
    r = subprocess.run(["git", "-C", d, *a], capture_output=True)
    if r.returncode: raise OSError(r.stderr.decode(errors="replace")[:200])
    return r.stdout.decode("utf-8", "replace")
def show(d, c, f):
    try: return git(d, "show", f"{c}:{f}")
    except OSError: return ""
def check(d, base, head):
    out = []; add = lambda g, f, n, t: out.append((g, f, n, t))
    st = [x.split("\t") for x in git(d, "diff", "--name-status", "-M", base, head).splitlines()]
    files, line = {}, 0; cur = None
    for l in git(d, "diff", "-U0", "-M", "--no-color", "--no-ext-diff", base, head).split("\n"):
        if l.startswith("+++ "): cur = l[6:] if l != "+++ /dev/null" else None; files.setdefault(cur, [[], 0])
        elif l.startswith("--- ") or l.startswith("diff "): pass
        elif m := re.match(r"@@ -\S+ \+(\d+)", l): line = int(m[1])
        elif l.startswith("+") and cur: files[cur][0].append((line, l[1:])); line += 1
        elif l.startswith("-") and cur: files[cur][1] += 1
    size = down = 0; manifests, locks = set(), set()
    for s in st:
        k, f = s[0][0], s[-1]; old = s[1]
        if re.search(r"(^|/)migrations?/.*\.sql$", old) and k in "MDR": add("G10", old, 0, "a migration that is already on main is never edited: add a new one")
        if TEST.search(old) and old.endswith(CODE) and k != "A": down += len(TESTS.findall(show(d, base, old)))
        if TEST.search(f) and f.endswith(CODE) and k != "D": down -= len(TESTS.findall(show(d, head, f)))
        if re.search(r"(^|/)(\.env(\..+)?|\.dev\.vars|.+\.(pem|p12|key|mobileprovision))$", f) and not f.endswith((".example", ".sample")) and k != "D": add("G12", f, 0, "secret file in the repo")
        if re.search(r"^\.claude/(settings|hooks|agents|commands|skills)|(^|/)\.mcp\.json$|^\.vscode/(tasks|settings)\.json$|^\.cursor/|^\.github/(safe|factory)/", f): add("G09", f, 0, "changes what an AI agent or the gate may do: owner only")
        if re.search(r"(^|/)(package\.json|Cargo\.toml|pyproject\.toml)$", f) and k != "D": manifests.add(f)
        if LOCK.search(f): locks.add(os.path.dirname(f))
    if down > 0: add("G04", "tests", 0, f"{down} fewer tests than before")
    for f, (ad, rem) in files.items():
        if not f or LOCK.search(f): continue
        t, c = bool(TEST.search(f)), f.endswith(CODE)
        if c and not t: size += len(ad) + rem
        if re.match(r"\.github/workflows/.*\.ya?ml$", f) and not re.search(r"^permissions:", show(d, head, f), re.M): add("G03", f, 1, "workflow has no top-level permissions")
        for n, l in ad:
            if len(l) > 20000: continue
            if SECRET.search(l) and "gate:fake" not in l: add("G01", f, n, "looks like a live key")
            if HIDDEN.search(l): add("G11", f, n, "hidden character")
            if f.startswith(".github/workflows/"):
                m = re.search(r"uses:\s*([^\s#]+)", l)
                if m and not m[1].startswith("./") and not re.search(r"@[0-9a-f]{40}$", m[1]): add("G02", f, n, "action not pinned to a full commit: " + m[1])
                if re.search(r"^\s*(?:-\s*)?(pull_request_target|workflow_run)\b", l): add("G03", f, n, "trigger runs outside code with your rights")
            if not c: continue
            if SKIP.search(l) and t: add("G04", f, n, "test skipped or narrowed")
            if f.endswith((".ts", ".tsx")) and re.search(r"(?::|\bas|<)\s*any\b(?!\w)|@ts-(?:ignore|nocheck)", l): add("G05", f, n, "type check switched off")
            if f.endswith(".py") and re.search(r"#\s*type:\s*ignore(?!\[)", l): add("G05", f, n, "type check switched off")
            if t or f == ".github/safe/safe_gate.py": continue
            if re.search(r"catch\s*(?:\(\w*\))?\s*\{\s*\}|\.catch\(\s*\(\w*\)\s*=>\s*(?:\{\s*\}|null|undefined)?\s*\)", l) or re.search(r"^\s*except(?:\s+Exception)?\s*:\s*(?:pass)?\s*$", l) and (l.rstrip().endswith("pass") or any(x[0] == n + 1 and x[1].strip() == "pass" for x in ad)): add("G06", f, n, "error swallowed in silence")
            if re.search(r"(?<![\w.])eval\(|new Function\(|shell\s*=\s*True|\|\s*(?:ba|z)?sh\b.*$" if not f.endswith((".rs", ".sh")) else r"curl[^|]*\|\s*(?:ba|z)?sh\b", l) and ("eval(" in l or "Function(" in l or "shell" in l or "curl" in l): add("G13", f, n, "runs text as code")
            if re.search(r"(?:prepare|execute|query|raw)\(\s*(?:`[^`]*\$\{|f[\"'][^\"']*\{|[\"'][^\"']*[\"']\s*(?:\+|%)\s*\w)", l) and re.search(r"\b(SELECT|INSERT|UPDATE|DELETE|WHERE)\b", l, re.I): add("G14", f, n, "SQL built from text: bind the value")
        if f.endswith(".sql"):
            for n, l in ad:
                if re.search(r"^\s*DROP\s+(TABLE|COLUMN|DATABASE)|\bDROP\s+COLUMN\b|^\s*DELETE\s+FROM\s+\w+\s*;|^\s*TRUNCATE\b", l, re.I): add("G10", f, n, "deletes data: needs a backup id and the owner")
    for m in manifests:
        dn = os.path.dirname(m); old, new = show(d, base, m), show(d, head, m)
        dep = lambda s: set(re.findall(r'^\s*"?[@\w./-]+"?\s*[:=]\s*(?:"[\^~=<>]*\d|\{[^}]*version).*$', s, re.M)) - set(re.findall(r'^\s*"?version"?\s*[:=].*$', s, re.M))
        if old and dep(new) - dep(old) and not any(dn == x or dn.startswith(x + "/") or x == "" for x in locks): add("G08", m, 0, "package changed, lock file did not")
    if size > 400: add("G07", "change", 0, f"{size} code lines without tests, limit 400: split it")
    return sorted(set(out))
def main():
    a = [x for x in sys.argv[1:] if not x.startswith("--")]; d = "."
    if "--dir" in sys.argv: d = sys.argv[sys.argv.index("--dir") + 1]; a.remove(d)
    try: hits = check(d, a[0], a[1])
    except (OSError, IndexError) as e: print("UNREAD", e); return 2
    ok = {x.strip() for x in os.environ.get("GATE_ALLOW", "").split(",")}; bad = [h for h in hits if h[0] not in ok]
    for g, f, n, t in hits: print(f"{'ALLOWED' if g in ok else 'REFUSED'} {g} {re.sub(r'[^ -~]', '?', f)}:{n} {t}")
    print(f"SAFE-GATE {'PASS' if not bad else 'FAIL'}: {len(bad)} refused, {len(hits) - len(bad)} allowed, 14 rules"); return 1 if bad else 0
if __name__ == "__main__": sys.exit(main())
