#!/usr/bin/env python3
"""Factory gate. Runs on GitHub from the main branch, never from the pull request. Standard library only.
It runs no code of the pull request: it reads facts from the GitHub API, then merges, tests main and undoes.
Environment: GITHUB_TOKEN, GITHUB_REPOSITORY, PR, COMMENT, COMMENT_USER, FACTORY_MERGE (on|off), GITHUB_API_URL.
Exit: 0 merged and main is green, or MERGE OFF with every check passed. 1 refused. 4 merged, main red, undone. 5 undo failed."""
import base64, json, os, re, sys, time, urllib.error, urllib.request
E = os.environ.get
API, REPO, OWNER = E("GITHUB_API_URL", "https://api.github.com"), E("GITHUB_REPOSITORY", ""), E("GITHUB_REPOSITORY", "/").split("/")[0]
MAX_LINES, WAIT_S, STEP_S = 150, int(E("GATE_WAIT_S", "2700")), float(E("GATE_STEP_S", "20"))
DENY = re.compile(r"^(\.github/|\.claude/|\.git)|(^|/)(LICENSE[^/]*|\.env[^/]*|[^/]*\.pem|wrangler\.[^/]*|Cargo\.toml|Cargo\.lock|package\.json|package-lock\.json|requirements[^/]*\.txt|setup\.py|build\.rs|\.npmrc)$")

def call(method, path, body=None):
    r = urllib.request.Request(API + "/repos/" + REPO + path, method=method, data=json.dumps(body).encode() if body is not None else None,
        headers={"Authorization": "Bearer " + E("GITHUB_TOKEN", ""), "Accept": "application/vnd.github+json", "Content-Type": "application/json"})
    with urllib.request.urlopen(r, timeout=30) as f:
        t = f.read(); return json.loads(t) if t else {}

def pages(path, key=None):
    out, n = [], 1
    while True:
        d = call("GET", f"{path}{'&' if '?' in path else '?'}per_page=100&page={n}"); d = d[key] if key else d
        out += d
        if len(d) < 100: return out
        n += 1

def check(pr, files, runs, verdict_sha, user):
    no = []
    if user != OWNER: no.append("verdict is not from " + OWNER)
    if pr["state"] != "open" or pr.get("draft"): no.append("pull request is not open")
    if not pr["head"]["ref"].startswith("claude/factory-"): no.append("branch name")
    if (pr["head"].get("repo") or {}).get("full_name") != REPO: no.append("comes from a fork")
    if pr["base"]["ref"] != "main": no.append("base is not main")
    if pr["user"]["login"] != OWNER: no.append("author is not " + OWNER)
    if verdict_sha != pr["head"]["sha"]: no.append("verdict is for another commit")
    n = sum(f["additions"] + f["deletions"] for f in files)
    if not 0 < n <= MAX_LINES: no.append(f"{n} changed lines, limit {MAX_LINES}")
    for f in files:
        for name in (f["filename"], f.get("previous_filename") or ""):
            if name and DENY.search(name): no.append("closed file " + name)
    if len([l for l in (pr["body"] or "").splitlines() if re.match(r"SOURCE: https://\S+$", l.strip())]) < 1: no.append("0 SOURCE lines")
    mine = E("GITHUB_JOB_NAME", "factory-gate")
    runs = [r for r in runs if r["name"] != mine]
    if not runs: no.append("0 CI checks")
    for r in runs:
        if r["status"] != "completed" or r["conclusion"] != "success": no.append(f"check {r['name']}: {r['conclusion'] or r['status']}")
    return no

def ci_on_main(sha):
    """Start ci.yml on main and wait. True only if the run of this exact commit is green."""
    call("POST", "/actions/workflows/ci.yml/dispatches", {"ref": "main"})
    end = time.time() + WAIT_S
    while time.time() < end:
        time.sleep(STEP_S)
        r = call("GET", f"/actions/workflows/ci.yml/runs?event=workflow_dispatch&head_sha={sha}&per_page=5")["workflow_runs"]
        if r and r[0]["status"] == "completed": return r[0]["conclusion"] == "success"
    return False

def undo(sha, title):
    """New commit on main with the tree of the commit before the merge. History stays, no force."""
    head = call("GET", "/git/ref/heads/main")["object"]["sha"]
    if head != sha: raise RuntimeError("main moved after the merge: undo by hand")
    parent = call("GET", "/git/commits/" + sha)["parents"][0]["sha"]
    tree = call("GET", "/git/commits/" + parent)["tree"]["sha"]
    c = call("POST", "/git/commits", {"message": f"Revert \"{title}\"\n\nFactory undo of {sha}: ci.yml was red on main.", "tree": tree, "parents": [sha]})
    call("PATCH", "/git/refs/heads/main", {"sha": c["sha"], "force": False})
    return c["sha"]

def main():
    m = re.match(r"FACTORY-VERDICT: PASS ([0-9a-f]{40})\s*$", (E("COMMENT") or "").splitlines()[0] if E("COMMENT") else "")
    if not m: print("REFUSED: no PASS verdict"); return 1
    num = int(E("PR", "0")); pr = call("GET", f"/pulls/{num}")
    no = check(pr, pages(f"/pulls/{num}/files"), pages(f"/commits/{pr['head']['sha']}/check-runs", "check_runs"), m[1], E("COMMENT_USER", ""))
    if no: print("REFUSED: " + "; ".join(no)); return 1
    if E("FACTORY_MERGE") != "on": print("MERGE OFF: every check passed, a person merges"); return 0
    title = f"{pr['title']} (#{num})"
    sha = call("PUT", f"/pulls/{num}/merge", {"merge_method": "squash", "sha": m[1], "commit_title": title})["sha"]
    print("MERGED " + sha)
    if ci_on_main(sha): print("MAIN GREEN " + sha); return 0
    try: print("UNDONE " + undo(sha, title)); code = 4
    except Exception as e: print("UNDO FAILED:", e); code = 5
    call("POST", f"/issues/{num}/comments", {"body": f"FACTORY-GATE: main was red after {sha}. " + ("The change is undone." if code == 4 else "The undo failed. Braylo has to look.")})
    return code

if __name__ == "__main__": sys.exit(main())
