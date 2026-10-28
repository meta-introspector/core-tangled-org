#!/usr/bin/env python3
# usage: merge-base.py <appview.db> [out.csv]
# pulls -> sh_uri,tip_commit,target_branch,merge_base,error, computed against bobbin's current refs.
# every pull gets a row; a failed one has an empty merge_base and why in error. failures are final.
# incremental: rows already in out.csv with the same tip are kept, not recomputed.
import csv, json, os, re, sqlite3, sys, urllib.error, urllib.parse, urllib.request
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

BOBBIN = os.environ.get("BOBBIN_URL", "https://api.next-dev.tangled.org") + "/xrpc"
FROM_RE = re.compile(r"^From ([0-9a-f]{40}) ", re.M)
SHA = re.compile(r"^[0-9a-f]{40}$")


def xrpc(nsid, **params):
    q = urllib.parse.urlencode([(k, v) for k, vs in params.items() for v in (vs if isinstance(vs, list) else [vs])])
    req = urllib.request.Request(f"{BOBBIN}/{nsid}?{q}", headers={"User-Agent": "tangled-sh-org-mergebase"})
    for _ in range(3):
        try:
            with urllib.request.urlopen(req, timeout=60) as resp:
                return json.loads(resp.read())
        except urllib.error.HTTPError as e:
            if e.code < 500:
                return None
        except Exception:
            pass
    raise RuntimeError(f"{nsid} {params} kept failing")


def tip_of(patch, source_rev):
    if source_rev:
        return source_rev
    shas = FROM_RE.findall((patch or "").lstrip())
    return shas[-1] if shas else None


def has(repo, sha):
    body = xrpc("org.tangled.temp.git.listCommits", repos=[repo], ranges=sha, limit=1)
    return bool(body and body.get("commits") and body["commits"][0].get("oid") == sha)


heads = {}


def check(pull):
    uri, target, branch, source, tip = pull
    if not tip or not SHA.match(tip):
        return uri, "no-tip"
    if not target or not branch:
        return uri, "no-target"
    branch = branch.removeprefix("refs/heads/")
    where = next((r for r in dict.fromkeys([source, target]) if r and has(r, tip)), None)
    if not where:
        return uri, "tip-unfetchable"
    if (target, branch) not in heads:
        heads[(target, branch)] = (xrpc("org.tangled.temp.git.getRef", repo=target, ref=branch) or {}).get("oid")
    head = heads[(target, branch)]
    if not head:
        return uri, "no-target-head"
    repos = [target] + ([where] if where != target else [])
    base = (xrpc("org.tangled.temp.git.getMergeBase", repos=repos, base=head, head=tip) or {}).get("commit")
    if not base:
        return uri, "no-merge-base"
    return uri, (tip, branch, base)


db = sqlite3.connect(f"file:{sys.argv[1]}?immutable=1", uri=True)
db.text_factory = lambda b: b.decode(errors="replace")
pulls = db.execute("""
    select p.at_uri, p.repo_did, p.target_branch, p.source_repo_did, s.patch, s.source_rev
    from pulls p join pull_submissions s on s.pull_at = p.at_uri
    where s.round_number = (select max(round_number) from pull_submissions where pull_at = p.at_uri)
""").fetchall()
pulls = [(uri, target, branch, source, tip_of(patch, rev)) for uri, target, branch, source, patch, rev in pulls]

out = sys.argv[2] if len(sys.argv) > 2 else "tmp/sh_org/merge-base.csv"
known = {}
if os.path.exists(out):
    with open(out, newline="") as f:
        for row in csv.DictReader(f):
            known[row["sh_uri"]] = row
todo = [p for p in pulls if p[0] not in known or known[p[0]]["tip_commit"] != (p[4] or "")]
print(len(pulls), "pulls,", len(todo), "to compute", file=sys.stderr)

with ThreadPoolExecutor(8) as ex:
    results = list(ex.map(check, todo))
print(Counter(r if isinstance(r, str) else "ok" for _, r in results), file=sys.stderr)

tips = {p[0]: p[4] or "" for p in pulls}
for uri, r in results:
    if isinstance(r, str):
        known[uri] = {"sh_uri": uri, "tip_commit": tips[uri], "target_branch": "", "merge_base": "", "error": r}
    else:
        tip, branch, base = r
        known[uri] = {"sh_uri": uri, "tip_commit": tip, "target_branch": branch, "merge_base": base, "error": ""}
with open(out + ".tmp", "w", newline="") as f:
    w = csv.DictWriter(f, ["sh_uri", "tip_commit", "target_branch", "merge_base", "error"], extrasaction="ignore")
    w.writeheader()
    for uri in sorted(known):
        w.writerow({"error": "", **known[uri]})
os.replace(out + ".tmp", out)
