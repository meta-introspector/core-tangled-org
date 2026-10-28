#!/usr/bin/env python3
import argparse, collections, html, json, sqlite3, threading, time, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ap = argparse.ArgumentParser()
ap.add_argument("--db", default="tmp/sh_org/hyd-b.db")
ap.add_argument("--hydrant", default="http://127.0.0.1:13011")
ap.add_argument("--port", type=int, default=8099)
args = ap.parse_args()

WINDOW = 300
STATES = ["pending", "seeding", "done", "failed"]
samples = collections.deque()
lock = threading.Lock()


def q(sql, params=()):
    conn = sqlite3.connect(f"file:{args.db}?mode=ro", uri=True)
    try:
        return conn.execute(sql, params).fetchall()
    finally:
        conn.close()


def sample():
    done = dict(q("SELECT kind, count(*) FROM accounts WHERE state = 'done' GROUP BY kind"))
    now = time.time()
    with lock:
        samples.append((now, done))
        while samples and samples[0][0] < now - WINDOW:
            samples.popleft()
        return samples[0]


def sampler():
    while True:
        try:
            sample()
        except Exception:
            pass
        time.sleep(15)


def table(head, rows):
    e = lambda v: html.escape("" if v is None else str(v))
    return ("<table><tr>" + "".join(f"<th>{e(h)}</th>" for h in head) + "</tr>"
            + "".join("<tr>" + "".join(f"<td>{e(c)}</td>" for c in r) + "</tr>" for r in rows)
            + "</table>")


def page():
    t0, done0 = sample()
    by = collections.defaultdict(dict)
    for kind, state, n in q("SELECT kind, state, count(*) FROM accounts GROUP BY 1, 2"):
        by[kind][state] = n
    acc, rate = [], []
    elapsed = (time.time() - t0) / 60
    for kind, c in sorted(by.items()):
        total = sum(c.values())
        done = c.get("done", 0)
        acc.append([kind, *(c.get(s, 0) for s in STATES), total, f"{100 * done / total:.1f}%"])
        per_min = (done - done0.get(kind, 0)) / elapsed if elapsed > 0 else 0
        left = c.get("pending", 0) + c.get("seeding", 0)
        eta = f"{left / per_min:.0f} min" if per_min > 0 else "-"
        rate.append([kind, f"{per_min:.1f}", left, eta])

    records = q("SELECT state, count(*) FROM records GROUP BY 1 ORDER BY 2 DESC")
    reasons = q("SELECT state, CASE WHEN state = 'skipped' AND note LIKE 'skipped: at://% is gone'"
                " THEN 'skipped: <uri> is gone'"
                " WHEN note LIKE 'knot \"%\" is not a public host' THEN 'knot <host> is not a public host'"
                " WHEN note LIKE 'artifact repo \"%\" is neither an at-uri nor a did'"
                " THEN 'artifact repo <repo> is neither an at-uri nor a did'"
                " ELSE note END, count(*)"
                " FROM records WHERE note IS NOT NULL AND state <> 'migrated'"
                " GROUP BY 1, 2 ORDER BY 3 DESC LIMIT 50")
    seeding = q("SELECT 'seeded', count(*) FROM migrated WHERE seeded = 1")
    seeding += q("SELECT 'unseeded, account ' || coalesce(a.state, 'missing'), count(*) FROM seedable s"
                 " LEFT JOIN accounts a ON a.did = substr(s.org_uri, 6, instr(substr(s.org_uri, 6), '/') - 1)"
                 " GROUP BY 1 ORDER BY 2 DESC")
    failed = q("SELECT did, kind, retry_count, note FROM accounts WHERE state = 'failed' ORDER BY did")

    try:
        with urllib.request.urlopen(f"{args.hydrant}/stats", timeout=3) as r:
            hyd = table(["counter", "value"], sorted(json.load(r)["counts"].items()))
    except Exception as e:
        hyd = f"<p class=err>{html.escape(repr(e))}</p>"

    return f"""<!doctype html><meta charset=utf-8><title>sh_org</title>
<style>body{{font:14px monospace;margin:16px}}table{{border-collapse:collapse;margin-bottom:12px}}
td,th{{border:1px solid #ccc;padding:2px 8px;text-align:left}}.err{{color:#b00}}.row{{display:flex;gap:16px;align-items:flex-start;flex-wrap:wrap}}</style>
<main id=m><p>{html.escape(args.db)} &middot; {time.strftime('%H:%M:%S')}</p>
<h2>Accounts</h2>{table(["kind", *STATES, "total", "done %"], acc)}
<p>rate over last {elapsed:.1f} min</p>{table(["kind", "done/min", "pending+seeding", "ETA"], rate)}
<h2>Records</h2><div class=row>{table(["state", "count"], records)}{table(["org records", "count"], seeding)}</div>
<p>blocked: not stored in the DB (scheduler memory only); blocked records are counted under pending</p>
<h2>Top reasons (non-migrated records, by note)</h2>{table(["state", "note", "count"], reasons)}
<h2>Failed accounts ({len(failed)})</h2>{table(["did", "kind", "retry_count", "note"], failed)}
<h2>Hydrant</h2>{hyd}</main>
<script>setInterval(async()=>{{try{{const d=new DOMParser().parseFromString(await (await fetch("/")).text(),"text/html");m.replaceWith(d.getElementById("m"))}}catch(e){{}}}},5000)</script>"""


class H(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path != "/":
            return self.send_error(404)
        try:
            body, code = page().encode(), 200
        except Exception as e:
            body, code = html.escape(repr(e)).encode(), 500
        self.send_response(code)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(body)


threading.Thread(target=sampler, daemon=True).start()
ThreadingHTTPServer(("127.0.0.1", args.port), H).serve_forever()
