import { browser } from "$app/env";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { ClientResponseError, type BobbinContext } from "#lib/api/client.ts";
import { knotProcedure } from "#lib/api/cob.ts";
import { editPrivateKnots, getPreferences, hostOf as normalized } from "#lib/api/preferences.ts";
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

const hostOf = (knot: string) => knotOf(hostForKnot(normalized(knot)));

const hostsOf = (knots: string[]): KnotOrigin[] =>
	knots.flatMap((knot) => {
		try {
			return [hostOf(knot)];
		} catch {
			return [];
		}
	});

export const knowKnots = (held: Held, knots: string[]): Held => {
	const added = hostsOf(knots.filter(Boolean)).filter((knot) => !(knot in held.knots));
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
	if (!repo.private || !repo.repoDid || !repo.knot) return held;
	const knot = hostOf(repo.knot);
	if (held.repos[repo.repoDid]?.knot === knot) return held;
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

export const leaseOnce = async (
	agent: OAuthUserAgent,
	repo: { repoDid: string; knot: string }
): Promise<void> => {
	try {
		const held = { knots: {}, repos: { [repo.repoDid]: { knot: hostOf(repo.knot) } } };
		await refreshLeases(agent, held, Date.now());
	} catch {}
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

export interface PrivateKnots {
	ctx: BobbinContext;
	stored: string[];
	keep: string[];
}

// held.knots[knot] === now skips knots that failed or weren't polled this pass
export const privateKnotChanges = (held: Held, { stored, keep }: PrivateKnots, now: number) => {
	const holding = Object.values(held.repos).map((repo) => repo.knot);
	const always = hostsOf(keep);
	const kept = hostsOf(stored);
	return {
		add: [...new Set(holding)].filter((knot) => !kept.includes(knot)),
		remove: kept.filter(
			(knot) => held.knots[knot] === now && !holding.includes(knot) && !always.includes(knot)
		)
	};
};

let savedPrivateKnotsVersion = 0;
let savedPrivateKnots: { did: Did; version: number; knots: string[] } | undefined;

const savePrivateKnots = async (
	did: Did,
	pocket: PrivateKnots,
	held: Held,
	now: number,
	afterVersion: number
) => {
	let changes = privateKnotChanges(held, pocket, now);
	const newer =
		savedPrivateKnots?.did === did && savedPrivateKnots.version > afterVersion
			? hostsOf(savedPrivateKnots.knots)
			: undefined;
	if (newer) {
		const removed = new Set(changes.remove);
		const wanted = new Set([
			...hostsOf(pocket.stored).filter((knot) => !removed.has(knot)),
			...changes.add
		]);
		changes = {
			add: [...wanted].filter((knot) => !newer.includes(knot)),
			remove: newer.filter((knot) => !wanted.has(knot))
		};
		pocket.stored = newer;
	}
	if (changes.add.length === 0 && changes.remove.length === 0) return;
	try {
		const version = ++savedPrivateKnotsVersion;
		pocket.stored = await editPrivateKnots(pocket.ctx, changes);
		savedPrivateKnots = { did, version, knots: pocket.stored };
	} catch {}
};

interface KeepRequest {
	knots: string[];
	pocket?: PrivateKnots;
	savedVersion: number;
}

interface Keeping extends KeepRequest {
	timer?: ReturnType<typeof setTimeout>;
}

const keepers = new Map<Did, Keeping>();
// serialize edits because pocket.stored is stale until the last edit returns
let saving = Promise.resolve();

export const stopLeases = () => {
	for (const keeper of keepers.values()) clearTimeout(keeper.timer);
	keepers.clear();
};

const runKeeper = async (agent: OAuthUserAgent, request?: KeepRequest): Promise<void> => {
	if (!browser) return;
	const did = didOf(agent.sub);
	const previous = keepers.get(did);
	clearTimeout(previous?.timer);
	const { knots, pocket, savedVersion } = request ??
		previous ?? {
			knots: [],
			savedVersion: savedPrivateKnotsVersion
		};
	const pass: Keeping = { knots, pocket, savedVersion };
	keepers.set(did, pass);
	const known = knowKnots(read(did), [...knots, ...(pocket?.stored ?? [])]);
	const now = Date.now();
	const held = await refreshLeases(agent, known, now).catch(() => known);
	if (keepers.get(did) !== pass) return;
	store(did, held);
	if (pocket)
		await (saving = saving.then(() =>
			keepers.get(did) === pass
				? savePrivateKnots(did, pocket, held, now, savedVersion)
				: undefined
		));
	if (keepers.get(did) !== pass) return;
	const wait = Math.min(nextDue(held) - Date.now(), DAY);
	pass.timer = setTimeout(() => void runKeeper(agent), Math.max(wait, HOUR));
};

export const keepLeases = (
	agent: OAuthUserAgent,
	knots: string[] = [],
	pocket?: PrivateKnots
): Promise<void> => runKeeper(agent, { knots, pocket, savedVersion: savedPrivateKnotsVersion });

export const forgetKnotLists = (agent: OAuthUserAgent, knots: string[]): void => {
	if (!browser) return;
	const did = didOf(agent.sub);
	const held = read(did);
	for (const knot of hostsOf(knots)) held.knots[knot] = 0;
	store(did, held);
};

type RememberedRepo = Parameters<typeof remember>[1];

export const keepLeasesOn = (agent: OAuthUserAgent, repos: RememberedRepo[]) => {
	if (!browser) return;
	const did = didOf(agent.sub);
	const held = read(did);
	const next = repos.reduce(remember, held);
	if (next === held) return;
	store(did, next);
	void runKeeper(agent);
};

export const keepLeaseOn = (agent: OAuthUserAgent, repo: RememberedRepo) =>
	keepLeasesOn(agent, [repo]);

export const keepLeasesFor = (
	ctx: BobbinContext,
	agent: OAuthUserAgent,
	primary: string
): (() => void) => {
	let current = true;
	void getPreferences(ctx)
		.catch(() => null)
		.then((saved) => {
			if (!current) return;
			const keep = [primary, ...(saved?.knots ?? [])];
			void keepLeases(agent, keep, { ctx, stored: saved?.privateKnots ?? [], keep });
		});
	return () => {
		current = false;
		stopLeases();
	};
};
