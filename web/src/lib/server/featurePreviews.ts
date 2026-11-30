import * as env from "$app/env/private";
import { isDid } from "@atcute/lexicons/syntax";
import { building } from "$app/env";
import { env as workerEnv, waitUntil } from "cloudflare:workers";
import type { ViewerClaims } from "#lib/server/viewer.ts";

const KEY = "previews";
const REFRESH_MS = 30_000;
const MAX_LENGTH = 64 * 1024;
const EMPTY: readonly string[] = [];
type Read = () => Promise<string | null>;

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
	let warned = false;
	let inFlight = false;
	let nextRefresh = -Infinity;

	const warnOnce = () => {
		if (warned) return;
		warned = true;
		warn();
	};
	const set = (text: string | null) => {
		try {
			snapshot = parse(text);
		} catch {
			warnOnce();
		}
	};

	return {
		set,
		forDid(did: string | undefined): readonly string[] {
			if (!did) return EMPTY;
			const { everyone, byDid } = snapshot;
			const own = byDid.get(did);
			return own && everyone.length ? [...own, ...everyone] : (own ?? everyone);
		},
		refresh(read: Read | undefined, now = Date.now()): Promise<void> | undefined {
			if (!read || inFlight || now < nextRefresh) return;
			inFlight = true;
			nextRefresh = now + REFRESH_MS;
			return Promise.resolve()
				.then(read)
				.then(set)
				.catch(warnOnce)
				.finally(() => {
					inFlight = false;
				});
		}
	};
};

const apiRead = (): Read | undefined => {
	const account = env.FEATURE_PREVIEWS_KV_ACCOUNT_ID;
	const namespace = env.FEATURE_PREVIEWS_KV_NAMESPACE_ID;
	const token = env.FEATURE_PREVIEWS_KV_TOKEN;
	if (!account && !namespace && !token) return;
	return async () => {
		if (!account || !namespace || !token) throw new Error("Incomplete preview KV config");
		const url = `https://api.cloudflare.com/client/v4/accounts/${encodeURIComponent(account)}/storage/kv/namespaces/${encodeURIComponent(namespace)}/values/${KEY}`;
		const res = await fetch(url, {
			headers: { authorization: `Bearer ${token}` },
			redirect: "error",
			signal: AbortSignal.timeout(5_000)
		});
		if (!res.ok) {
			await res.body?.cancel();
			throw new Error("Preview KV read failed");
		}
		return res.text();
	};
};

const previews = createPreviewStore();

const workerBinding = () => {
	const binding = workerEnv.FEATURE_PREVIEWS;
	return binding && typeof binding === "object" ? binding : undefined;
};

export const startFeaturePreviews = () => {
	if (workerBinding()) return;
	const read = typeof waitUntil === "function" ? undefined : apiRead();
	if (read) {
		const tick = () => void previews.refresh(read);
		tick();
		setInterval(tick, REFRESH_MS).unref();
	} else if (typeof env.FEATURE_PREVIEWS === "string") previews.set(env.FEATURE_PREVIEWS);
};

export const viewerPreviews = (viewer: ViewerClaims | null, did: string | undefined) => {
	if (building) return EMPTY;
	const binding = workerBinding();
	if (binding) {
		// a worker has no timer, so the refresh waits for a request
		const refresh = previews.refresh(() => binding.get(KEY));
		if (refresh) waitUntil(refresh);
	}
	return viewer && viewer.did === did && viewer.expiresAt > Date.now()
		? previews.forDid(did)
		: EMPTY;
};
