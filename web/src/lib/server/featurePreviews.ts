import * as env from "$app/env/private";
import { isDid } from "@atcute/lexicons/syntax";
import { building } from "$app/env";
import { env as workerEnv, waitUntil } from "cloudflare:workers";
import type { ViewerClaims } from "#lib/server/viewer.ts";

const KEY = "previews";
const REFRESH_MS = 3_000;
const MAX_LENGTH = 64 * 1024;
const EMPTY: readonly string[] = [];
type Reply = { text: string; etag?: string } | "unchanged";
type Read = (etag: string | undefined) => Promise<Reply>;

type Snapshot = { everyone: readonly string[]; byDid: ReadonlyMap<string, readonly string[]> };
const empty = { everyone: EMPTY, byDid: new Map<string, readonly string[]>() };

const isMember = (value: unknown): value is string =>
	typeof value === "string" && (value === "*" || isDid(value));

const parse = (text: string | null): Snapshot => {
	if (text === null || text.length > MAX_LENGTH) throw new Error("Invalid preview list");
	const value: unknown = JSON.parse(text);
	if (value === null || typeof value !== "object" || Array.isArray(value))
		throw new Error("Invalid preview list");
	const everyone: string[] = [];
	const byDid = new Map<string, string[]>();
	for (const [flag, dids] of Object.entries(value)) {
		if (!Array.isArray(dids) || !dids.every(isMember)) throw new Error("Invalid preview list");
		if (dids.includes("*")) {
			everyone.push(flag);
			continue;
		}
		for (const did of new Set(dids)) {
			const flags = byDid.get(did);
			if (flags) flags.push(flag);
			else byDid.set(did, [flag]);
		}
	}
	return { everyone, byDid };
};

export const createPreviewStore = (
	warn = () => console.warn("[feature-previews] could not load previews")
) => {
	let snapshot: Snapshot = empty;
	let etag: string | undefined;
	let warned = false;
	let inFlight = false;
	let nextRefresh = -Infinity;

	const warnOnce = () => {
		if (warned) return;
		warned = true;
		warn();
	};
	const receive = (reply: Reply) => {
		if (reply === "unchanged") return;
		snapshot = parse(reply.text);
		etag = reply.etag;
	};
	// a failed or garbled read keeps the last good list
	const poll = (read: Read): Promise<void> | undefined => {
		if (inFlight) return;
		inFlight = true;
		return Promise.resolve()
			.then(() => read(etag))
			.then(receive)
			.catch(warnOnce)
			.finally(() => {
				inFlight = false;
			});
	};

	return {
		set(text: string | null) {
			try {
				snapshot = parse(text);
			} catch {
				warnOnce();
			}
		},
		forDid(did: string | undefined): readonly string[] {
			if (!did) return EMPTY;
			const { everyone, byDid } = snapshot;
			const own = byDid.get(did);
			return own && everyone.length ? [...own, ...everyone] : (own ?? everyone);
		},
		// no interval gate like refresh has, because a timer firing a ms early would lose its tick
		poll,
		refresh(read: Read | undefined, now = Date.now()): Promise<void> | undefined {
			if (!read || now < nextRefresh) return;
			const pending = poll(read);
			if (pending) nextRefresh = now + REFRESH_MS;
			return pending;
		}
	};
};

const urlRead = (): Read | undefined => {
	const base = env.FEATURE_PREVIEWS_URL;
	const token = env.FEATURE_PREVIEWS_TOKEN;
	if (!base && !token) return;
	return async (etag) => {
		if (!base || !token) throw new Error("Incomplete preview worker config");
		const res = await fetch(`${base.replace(/\/+$/, "")}/previews`, {
			headers: { authorization: `Bearer ${token}`, ...(etag && { "if-none-match": etag }) },
			redirect: "error",
			signal: AbortSignal.timeout(REFRESH_MS)
		});
		if (res.status === 304) return "unchanged";
		if (!res.ok) {
			await res.body?.cancel();
			throw new Error("Preview worker read failed");
		}
		return { text: await res.text(), etag: res.headers.get("etag") ?? undefined };
	};
};

const previews = createPreviewStore();

const workerBinding = () => {
	const binding = workerEnv.FEATURE_PREVIEWS;
	return binding && typeof binding === "object" ? binding : undefined;
};

export const startFeaturePreviews = () => {
	if (workerBinding()) return;
	const read = typeof waitUntil === "function" ? undefined : urlRead();
	if (read) {
		const tick = () => void previews.poll(read);
		tick();
		setInterval(tick, REFRESH_MS).unref();
	} else if (typeof env.FEATURE_PREVIEWS === "string") previews.set(env.FEATURE_PREVIEWS);
};

export const viewerPreviews = (viewer: ViewerClaims | null, did: string | undefined) => {
	if (building) return EMPTY;
	const binding = workerBinding();
	if (binding) {
		// a worker has no timer, so the refresh waits for a request
		const refresh = previews.refresh(async () => {
			const text = await binding.get(KEY);
			if (text === null) throw new Error("Missing previews");
			return { text };
		});
		if (refresh) waitUntil(refresh);
	}
	return viewer && viewer.did === did && viewer.expiresAt > Date.now()
		? previews.forDid(did)
		: EMPTY;
};
