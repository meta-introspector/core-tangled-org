import { browser } from "$app/env";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { ClientResponseError } from "#lib/api/client.ts";
import { knotProcedure } from "#lib/api/cob.ts";
import { buildUrl, hostForKnot, toResponseError } from "#lib/api/_request.ts";
import { didOf, knotOf, nsidOf, type Did, type KnotOrigin } from "#lib/api/syntax.ts";
import { MissingGrant, mintServiceAuth, serviceDidForHost } from "#lib/auth/agent.ts";

export const REFRESH_LEASE_NSID = nsidOf("org.tangled.space.refreshLease");
export const LIST_SPACES_NSID = nsidOf("org.tangled.space.listSpaces");

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const KEY_PREFIX = "tangled.leases.";

export interface HeldRepo {
	knot: KnotOrigin;
	at?: number;
	expiresAt?: number;
}

export interface Held {
	knots: Record<string, number>;
	repos: Record<string, HeldRepo>;
}

const hostOf = (knot: string) => knotOf(hostForKnot(knot));

export const knowKnots = (held: Held, knots: string[]): Held => {
	const added = knots
		.filter(Boolean)
		.map(hostOf)
		.filter((knot) => !(knot in held.knots));
	if (added.length === 0) return held;
	return {
		...held,
		knots: { ...held.knots, ...Object.fromEntries(added.map((knot) => [knot, 0])) }
	};
};

export const remember = (
	held: Held,
	repo: { repoDid?: string; knot: string; private: boolean }
): Held => {
	if (!repo.private || !repo.repoDid || !repo.knot || held.repos[repo.repoDid]) return held;
	const knot = hostOf(repo.knot);
	return { ...knowKnots(held, [knot]), repos: { ...held.repos, [repo.repoDid]: { knot } } };
};

// the knot ignores a refresh within an hour of the last one
const dueAt = ({ at, expiresAt }: HeldRepo): number =>
	at === undefined || expiresAt === undefined ? 0 : at + Math.max((expiresAt - at) / 2, HOUR);

export const nextDue = (held: Held): number => Math.min(...Object.values(held.repos).map(dueAt));

const refused = (cause: unknown) =>
	cause instanceof ClientResponseError && (cause.status === 400 || cause.status === 404);

const listSpaces = async (agent: OAuthUserAgent, knot: KnotOrigin): Promise<string[]> => {
	const token = await mintServiceAuth(agent, {
		aud: serviceDidForHost(knot),
		lxm: LIST_SPACES_NSID
	});
	const spaces: string[] = [];
	let cursor: string | undefined;
	do {
		const response = await fetch(
			buildUrl(`https://${knot}`, LIST_SPACES_NSID, { limit: 100, cursor }),
			{ headers: { accept: "application/json", authorization: `Bearer ${token}` } }
		);
		if (!response.ok) throw await toResponseError(response);
		const page = (await response.json()) as { cursor?: string; spaces: { uri: string }[] };
		spaces.push(...page.spaces.map((space) => space.uri));
		cursor = page.cursor;
	} while (cursor);
	return spaces;
};

const listed = async (agent: OAuthUserAgent, held: Held, knot: KnotOrigin, now: number) => {
	let spaces: string[];
	try {
		spaces = await listSpaces(agent, knot);
	} catch (cause) {
		if (cause instanceof MissingGrant) throw cause;
		return held;
	}
	const repos = Object.fromEntries(
		Object.entries(held.repos).filter(
			([did, repo]) => repo.knot !== knot || spaces.includes(did)
		)
	);
	for (const did of spaces) repos[did] ??= { knot };
	return { knots: { ...held.knots, [knot]: now }, repos };
};

const refreshed = async (agent: OAuthUserAgent, held: Held, did: string, now: number) => {
	const { knot } = held.repos[did];
	try {
		const { leases } = await knotProcedure<{ leases: { expiresAt: string }[] }>(
			agent,
			knot,
			didOf(did),
			REFRESH_LEASE_NSID,
			{},
			{ invalidate: false }
		);
		// no leases means no indexer is allowed, so look again in a day
		const expiresAt =
			leases.length > 0
				? Math.min(...leases.map((lease) => Date.parse(lease.expiresAt)))
				: now + 2 * DAY;
		return { ...held, repos: { ...held.repos, [did]: { knot, at: now, expiresAt } } };
	} catch (cause) {
		if (cause instanceof MissingGrant) throw cause;
		if (!refused(cause)) return held;
		const { [did]: _gone, ...repos } = held.repos;
		return { ...held, repos };
	}
};

export const refreshLeases = async (
	agent: OAuthUserAgent,
	held: Held,
	now: number
): Promise<Held> => {
	let next = held;
	try {
		for (const [knot, listedAt] of Object.entries(held.knots))
			if (listedAt + HOUR <= now) next = await listed(agent, next, knot as KnotOrigin, now);
		for (const [did, repo] of Object.entries(next.repos))
			if (dueAt(repo) <= now) next = await refreshed(agent, next, did, now);
		return next;
	} catch (cause) {
		if (cause instanceof MissingGrant) return held;
		throw cause;
	}
};

const read = (did: Did): Held => {
	try {
		const parsed = JSON.parse(localStorage.getItem(KEY_PREFIX + did) ?? "null") as Held | null;
		return parsed?.knots && !Array.isArray(parsed.knots) && parsed.repos
			? parsed
			: { knots: {}, repos: {} };
	} catch {
		return { knots: {}, repos: {} };
	}
};

const store = (did: Did, held: Held) => {
	try {
		localStorage.setItem(KEY_PREFIX + did, JSON.stringify(held));
	} catch {}
};

let keeping: object | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;

export const stopLeases = () => {
	keeping = null;
	clearTimeout(timer);
};

export const keepLeases = async (agent: OAuthUserAgent, knots: string[] = []): Promise<void> => {
	if (!browser) return;
	stopLeases();
	const pass = {};
	keeping = pass;
	const did = didOf(agent.sub);
	const known = knowKnots(read(did), knots);
	const held = await refreshLeases(agent, known, Date.now()).catch(() => known);
	if (keeping !== pass) return;
	store(did, held);
	const wait = Math.min(nextDue(held) - Date.now(), DAY);
	timer = setTimeout(() => void keepLeases(agent), Math.max(wait, HOUR));
};

export const keepLeaseOn = (
	agent: OAuthUserAgent,
	repo: { repoDid?: string; knot: string; private: boolean }
) => {
	if (!browser) return;
	const did = didOf(agent.sub);
	const held = read(did);
	const next = remember(held, repo);
	if (next === held) return;
	store(did, next);
	void keepLeases(agent);
};
