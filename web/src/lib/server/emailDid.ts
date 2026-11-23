import { isDid } from "@atcute/lexicons/syntax";
import type { Fetch } from "#lib/fetch.ts";
import { getConfig } from "#lib/server/config.ts";

const MAX_LOOKUPS = 250;
const MAX_KEY_BYTES = 512;
const encoder = new TextEncoder();
const MAX_QUERY_LENGTH = 8_192;
const MAX_ENTRIES = 10_000;
const WORKER_TIMEOUT_MS = 15_000;
const HIT_TTL_MS = 60_000;
const MISS_TTL_MS = 10_000;

type Value = string | null;

const batchKeys = (emails: readonly string[]) => {
	const keys = new Map<string, string>();
	const seen = new Set<string>();
	let count = 0;
	let length = 0;
	for (const email of emails) {
		if (!email) continue;
		if (++count > MAX_LOOKUPS) break;
		const key = email.toLowerCase();
		if (
			key.startsWith("__") ||
			!key.includes("@") ||
			encoder.encode(key).byteLength > MAX_KEY_BYTES
		)
			continue;
		if (!seen.has(key)) {
			length += new URLSearchParams({ emails: key }).toString().length + 1;
			if (length > MAX_QUERY_LENGTH) break;
			seen.add(key);
		}
		keys.set(email, key);
	}
	return keys;
};

const fetchBatch = async (fetch: Fetch, url: string, token: string, keys: string[]) => {
	const values = new Map<string, Value>();
	const query = new URLSearchParams(keys.map((key) => ["emails", key]));
	try {
		const res = await fetch(`${url}/?${query}`, {
			credentials: "omit",
			headers: { authorization: `Bearer ${token}` },
			signal: AbortSignal.timeout(WORKER_TIMEOUT_MS)
		});
		if (!res.ok) return values;
		const body: unknown = await res.json();
		if (body === null || typeof body !== "object" || Array.isArray(body)) return values;
		// workers without this header return null for kv errors too
		const authoritative = res.headers.get("x-email-did-authoritative-misses") === "1";
		for (const key of keys) {
			if (!Object.hasOwn(body, key)) continue;
			const value = (body as Record<string, unknown>)[key];
			if ((value === null && authoritative) || (typeof value === "string" && isDid(value))) {
				values.set(key, value);
			}
		}
	} catch {
		return values;
	}
	return values;
};

export const createEmailDidResolver = (url: string, token: string, limit = MAX_ENTRIES) => {
	const cache = new Map<string, { value: Value; expires: number }>();
	const pending = new Map<string, Promise<Value | undefined>>();

	return async (fetch: Fetch, emails: readonly string[]): Promise<Map<string, string>> => {
		const keys = batchKeys(emails);
		const requests = new Map<string, Value | Promise<Value | undefined>>();
		const missing: string[] = [];
		const now = Date.now();
		for (const key of new Set(keys.values())) {
			const hit = cache.get(key);
			if (hit) {
				cache.delete(key);
				if (hit.expires > now) {
					cache.set(key, hit);
					requests.set(key, hit.value);
					continue;
				}
			}
			const active = pending.get(key);
			if (active) requests.set(key, active);
			else missing.push(key);
		}

		if (missing.length > 0) {
			const batch = fetchBatch(fetch, url, token, missing);
			for (const key of missing) {
				if (pending.size >= limit) {
					requests.set(
						key,
						batch.then((values) => values.get(key))
					);
					continue;
				}
				const request = batch.then((values) => {
					pending.delete(key);
					const value = values.get(key);
					if (value !== undefined) {
						cache.set(key, {
							value,
							expires: Date.now() + (value === null ? MISS_TTL_MS : HIT_TTL_MS)
						});
						if (cache.size > limit) cache.delete(cache.keys().next().value!);
					}
					return value;
				});
				pending.set(key, request);
				requests.set(key, request);
			}
		}

		const result = new Map<string, string>();
		for (const [email, key] of keys) {
			const did = await requests.get(key);
			if (did) result.set(email, did);
		}
		return result;
	};
};

let source:
	{ url: string; token: string; resolve: ReturnType<typeof createEmailDidResolver> } | undefined;

export const resolveEmailToDid = async (
	fetch: Fetch,
	emails: readonly string[],
	platform?: App.Platform
) => {
	if (emails.length === 0) return new Map<string, string>();
	const { emailDidUrl: url, emailDidToken: token } = getConfig(platform);
	if (!url || !token) return new Map<string, string>();
	if (source?.url !== url || source.token !== token) {
		source = { url, token, resolve: createEmailDidResolver(url, token) };
	}
	return source.resolve(fetch, emails);
};
