#!/usr/bin/env python3
# Replays sh_org's (owner, lowercase(name)) rule (migrate::name_holder) over sh_org4 + appview.
import csv, re, sqlite3
from collections import defaultdict
H = re.compile(r'^([a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?\.)+[a-zA-Z]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$')
NOT_KNOT = set(open('crates/sh_org/src/not-knot.txt').read().split())
public = lambda h: len(h) <= 253 and bool(H.match(h)) and h not in NOT_KNOT
s = sqlite3.connect('file:tmp/sh_org4.db?mode=ro', uri=True)
a = sqlite3.connect('file:tmp/sh_org/appview-1022.db?mode=ro', uri=True)
claims = defaultdict(list)
for owner, ln, did, knot, created in s.execute(
        "SELECT r.sh_did, lower(coalesce(json_extract(r.sh_record,'$.name'), r.sh_rkey)), a.repo_did,"
        " coalesce(json_extract(r.sh_record,'$.knot'),''), r.created_at FROM records r JOIN repo_aliases a"
        " ON a.sh_did=r.sh_did AND a.sh_rkey=r.sh_rkey WHERE r.sh_nsid='sh.tangled.repo'"
        " AND r.state NOT IN ('deleted','malformed','skipped') ORDER BY r.created_at, a.repo_did"):
    if public(knot): claims[(owner, ln)].append((did, created))
by_rkey = {(o, k): d for o, k, d in a.execute("SELECT did, rkey, NULLIF(repo_did,'') FROM repos")}
renames = {(o, k): d for o, k, d in a.execute(
    "SELECT rr.owner_did, rr.old_rkey, rr.repo_did FROM repo_renames rr JOIN repos r ON r.repo_did=rr.repo_did")}
by_name = defaultdict(set)
for o, n, d in a.execute("SELECT did, name, NULLIF(repo_did,'') FROM repos"):
    if d: by_name[(o, n.lower())].add(d)
out = []
for (o, ln), cs in claims.items():
    dids = {d for d, _ in cs}
    if len(dids) < 2: continue
    if by_rkey.get((o, ln)) in dids: holder, rule = by_rkey[(o, ln)], 'appview rkey'
    elif renames.get((o, ln)) in dids: holder, rule = renames[(o, ln)], 'appview rename'
    elif len(by_name[(o, ln)] & dids) == 1: holder, rule = next(iter(by_name[(o, ln)] & dids)), 'appview unique name'
    else: holder, rule = cs[-1][0], 'newest'
    for d in sorted(dids, key=lambda d: max(c for x, c in cs if x == d)):
        out.append((o, ln, d, max(c for x, c in cs if x == d), 'holder' if d == holder else 'ignored', rule))
with open('tmp/sh_org/repo-name-holders.csv', 'w', newline='') as f:
    w = csv.writer(f); w.writerow(['owner', 'lowercase_name', 'repo_did', 'newest_created_at', 'result', 'rule']); w.writerows(out)
from collections import Counter
print(len({(r[0], r[1]) for r in out}), 'groups', Counter(r[5] for r in out if r[4] == 'holder'), Counter(r[4] for r in out))
