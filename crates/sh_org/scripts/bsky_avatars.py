#!/usr/bin/env python3
# usage: bsky_avatars.py [sh_org.db] [out.csv] [hydrant url]
# Fetches app.bsky.actor.profile avatars, from each did's own PDS as hydrant resolves it, for
# every profile without its own avatar.
# Keeps rows already in out.csv; a did that errors is left out, so sh_org fetches it itself.
import csv, json, os, sqlite3, sys, time, urllib.error, urllib.request
from concurrent.futures import ThreadPoolExecutor

db = sys.argv[1] if len(sys.argv) > 1 else "tmp/sh_org2.db"
out = sys.argv[2] if len(sys.argv) > 2 else "tmp/sh_org/bsky-avatars.csv"
hydrant = sys.argv[3] if len(sys.argv) > 3 else os.environ.get("HYDRANT_URL", "ws://hyd-eu-1")
hydrant = hydrant.replace("wss://", "https://").replace("ws://", "http://").rstrip("/")

rows = {}
if os.path.exists(out):
    with open(out) as f:
        rows = {r["did"]: r for r in csv.DictReader(f)}

conn = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
dids = [d for (d,) in conn.execute(
    "SELECT DISTINCT sh_did FROM records WHERE sh_nsid = 'sh.tangled.actor.profile'"
    " AND state != 'deleted' AND json_extract(sh_record, '$.avatar') IS NULL")
    if d not in rows]
print(f"{len(rows)} cached, {len(dids)} to fetch", file=sys.stderr)


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "sh_org-bsky-avatars"})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.load(r)


def pds(did):
    try:
        return get(f"{hydrant}/xrpc/blue.microcosm.identity.resolveMiniDoc?identifier={did}")["pds"].rstrip("/")
    except urllib.error.HTTPError as e:
        if e.code in (400, 404):
            return None
        raise


def fetch(did):
    try:
        base = pds(did)
    except Exception:
        return did, None
    if base is None:
        return did, {"did": did, "cid": "", "mime_type": "", "size": ""}
    url = f"{base}/xrpc/com.atproto.repo.getRecord?repo={did}&collection=app.bsky.actor.profile&rkey=self"
    try:
        answer = get(url)
    except urllib.error.HTTPError as e:
        try:
            answer = json.load(e)
        except Exception:
            return did, None
        if answer.get("error") == "RecordNotFound":
            return did, {"did": did, "cid": "", "mime_type": "", "size": ""}
        return did, None
    except Exception:
        return did, None
    avatar = (answer.get("value") or {}).get("avatar")
    if not isinstance(avatar, dict):
        return did, {"did": did, "cid": "", "mime_type": "", "size": ""}
    link = (avatar.get("ref") or {}).get("$link")
    if not link or "size" not in avatar:
        return did, None  # legacy blob shape: leave it to sh_org
    return did, {"did": did, "cid": link, "mime_type": avatar.get("mimeType", ""), "size": avatar["size"]}


failed = 0
start = time.monotonic()
new = not os.path.exists(out)
with open(out, "a", newline="") as f, ThreadPoolExecutor(32) as pool:
    w = csv.DictWriter(f, ["did", "cid", "mime_type", "size"], lineterminator="\n")
    if new:
        w.writeheader()
    for i, (did, row) in enumerate(pool.map(fetch, dids), 1):
        if row is None:
            failed += 1
        else:
            w.writerow(row)
            f.flush()
        if i % 200 == 0 or i == len(dids):
            rate = i / (time.monotonic() - start)
            eta = (len(dids) - i) / rate
            print(f"{i}/{len(dids)} {failed} failed, {rate:.1f}/s, eta {eta / 60:.1f} min", file=sys.stderr, flush=True)
