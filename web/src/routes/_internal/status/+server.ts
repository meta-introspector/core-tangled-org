import { json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import { summarize, type Beat, type Status } from "#lib/status.ts";

const HEARTBEATS = "https://status.tangled.org/api/status-page/heartbeat/tangled";
const TTL_MS = 60_000;

// kuma sends no cors headers, and one fetch a minute per instance keeps it off kuma's back
let cached: { status: Status; at: number } | undefined;

export const GET: RequestHandler = async ({ fetch }) => {
	if (!cached || Date.now() - cached.at > TTL_MS) {
		let status: Status = "unknown";
		try {
			const res = await fetch(HEARTBEATS, { signal: AbortSignal.timeout(5_000) });
			if (res.ok) {
				const body = (await res.json()) as { heartbeatList?: Record<string, Beat[]> };
				status = summarize(body.heartbeatList ?? {});
			}
		} catch {
			status = "unknown";
		}
		cached = { status, at: Date.now() };
	}
	return json({ status: cached.status }, { headers: { "cache-control": "public, max-age=60" } });
};
