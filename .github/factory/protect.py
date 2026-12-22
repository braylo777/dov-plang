#!/usr/bin/env python3
"""Factory protect. Reads .github/factory/protect.json. Standard library only. Changes nothing.
1 KNOWN HOLES: every package in the lock files against api.osv.dev. A hole that is not in "accepted" = FAIL.
2 LIVE = REPO: each "live" pair [url, file] must have the same sha256. 3 UP: each "up" address answers with its status.
Exit 0 all pass, 1 a check failed, 2 a source could not be read."""
import hashlib, json, os, re, sys, tomllib, urllib.error, urllib.request
OSV = os.environ.get("OSV_URL", "https://api.osv.dev") + "/v1/querybatch"
def get(url, data=None):
    r = urllib.request.Request(url, data=data, headers={"User-Agent": "repo-protect", "Content-Type": "application/json", "Cache-Control": "no-cache"})
    try:
        with urllib.request.urlopen(r, timeout=30) as f: return f.status, f.read()
    except urllib.error.HTTPError as e: return e.code, e.read()
def packages(path):
    if path.endswith("package-lock.json"):
        for k, v in json.load(open(path)).get("packages", {}).items():
            if "node_modules/" in k and v.get("version") and not v.get("link"): yield "npm", v.get("name") or k.rsplit("node_modules/", 1)[1], v["version"], bool(v.get("dev"))
    else:
        for p in tomllib.load(open(path, "rb")).get("package", []):
            if p.get("source", "").startswith("registry+"): yield "crates.io", p["name"], p["version"], False
def main():
    c = json.load(open(".github/factory/protect.json")); ok = True
    pk = sorted({x[:3] for f in c["locks"] for x in packages(f) if not (x[3] and not c.get("dev_packages"))}); new = []
    try:
        for i in range(0, len(pk), 500):
            q = [{"package": {"ecosystem": e, "name": n}, "version": v} for e, n, v in pk[i:i + 500]]
            st, body = get(OSV, json.dumps({"queries": q}).encode())
            if st != 200: raise OSError("status " + str(st))
            for (e, n, v), r in zip(pk[i:i + 500], json.loads(body)["results"]): new += [f"{x['id']} {n} {v}" for x in (r or {}).get("vulns", []) if x["id"] not in c["accepted"]]
        print(f"{'FAIL' if new else 'PASS'} known holes: {len(new)} new in {len(pk)} packages"); [print("  " + re.sub(r"[^\w .@/+:-]", "?", x)) for x in new[:40]]; ok &= not new
        for url, f in c["live"]:
            st, body = get(url); same = st == 200 and hashlib.sha256(body).digest() == hashlib.sha256(open(f, "rb").read()).digest()
            print(f"{'PASS' if same else 'FAIL'} live = repo: {f} status {st}"); ok &= same
        for url, want in c["up"]:
            st, _ = get(url); print(f"{'PASS' if st == want else 'FAIL'} up: {url} status {st}, needs {want}"); ok &= st == want
    except OSError as e: print("UNREAD", e); return 2
    return 0 if ok else 1
if __name__ == "__main__": sys.exit(main())
