import { browser } from "$app/env";
import { createBobbinClient, type BobbinContext } from "#lib/api/client.ts";
import { resolveRepoKnot } from "#lib/api/repo.ts";
import {
	capabilityOf,
	knotOf,
	type Capability,
	type Did,
	type KnotOrigin
} from "#lib/api/syntax.ts";
import { fetchPublic } from "#lib/publicFetch.ts";
import { serviceDidForHost } from "#lib/auth/agent.ts";

export const SOCIAL_WRITES_CAPABILITY = capabilityOf("knot-social-writes");
export const TFM_CAPABILITY = capabilityOf("tfm");
export const PRIVATE_REPOS_CAPABILITY = capabilityOf("knot-private-repos");
export const REPO_WRITE_TOKENS_CAPABILITY = capabilityOf("knot-repo-write-tokens");

const DESCRIBE_KNOT_NSID = "org.tangled.knot.describeKnot";
export const CAPABILITY_TTL_MS = 5 * 60_000;
const FAILED_PROBE_TTL_MS = 30_000;
const PROBE_TIMEOUT_MS = 10_000;

const probes = new Map<KnotOrigin, { at: number; capabilities: readonly Capability[] | null }>();
const asking = new Map<KnotOrigin, Promise<readonly Capability[] | null>>();

const capabilitiesOf = (body: unknown): readonly Capability[] | null => {
	if (typeof body !== "object" || body === null) return null;
	const { capabilities } = body as Record<string, unknown>;
	if (!Array.isArray(capabilities)) return null;
	return capabilities.every((token) => typeof token === "string")
		? capabilities.map(capabilityOf)
		: null;
};

const describeKnot = async (knot: KnotOrigin): Promise<readonly Capability[] | null> => {
	const response = await fetchPublic(fetch, `https://${knot}/xrpc/${DESCRIBE_KNOT_NSID}`, {
		headers: { accept: "application/json" },
		signal: AbortSignal.timeout(PROBE_TIMEOUT_MS)
	});
	if (response.status === 404) return [];
	if (!response.ok) return null;
	return capabilitiesOf(await response.json().catch(() => null));
};

const describeKnotViaWeb = async (knot: KnotOrigin): Promise<readonly Capability[] | null> => {
	const response = await fetch(`/_internal/knot/${knot}`, {
		signal: AbortSignal.timeout(PROBE_TIMEOUT_MS)
	});
	if (!response.ok) return null;
	return capabilitiesOf(await response.json().catch(() => null));
};

export const knotCapabilities = async (
	knot: KnotOrigin,
	now: () => number = Date.now
): Promise<readonly Capability[] | null> => {
	const cached = probes.get(knot);
	const ttl = cached?.capabilities === null ? FAILED_PROBE_TTL_MS : CAPABILITY_TTL_MS;
	if (cached && now() - cached.at < ttl) return cached.capabilities;
	const pending = asking.get(knot);
	if (pending) return pending;
	const probe = (browser ? describeKnotViaWeb : describeKnot)(knot)
		.catch(() => null)
		.finally(() => asking.delete(knot));
	asking.set(knot, probe);
	const capabilities = await probe;
	probes.set(knot, { at: now(), capabilities });
	return capabilities;
};

export const writeTokenAudience = async (knot: KnotOrigin, repo: Did): Promise<Did> =>
	(await knotCapabilities(knot))?.includes(REPO_WRITE_TOKENS_CAPABILITY)
		? repo
		: serviceDidForHost(knot);

export const mentionsSupported = async (knot: KnotOrigin): Promise<boolean> =>
	(await knotCapabilities(knot))?.includes(TFM_CAPABILITY) ?? false;

export class PrivateReposUnsupported extends Error {
	constructor(
		readonly knot: string,
		unreachable: boolean
	) {
		super(
			unreachable
				? `Couldn't ask ${knot} whether it can host private repositories. Try again later.`
				: `${knot} can't host private repositories yet. Ask its admin to update the knot, or choose another.`
		);
		this.name = "PrivateReposUnsupported";
	}
}

const capabilitiesOfHost = (knot: string): Promise<readonly Capability[] | null> => {
	try {
		return knotCapabilities(knotOf(knot));
	} catch {
		return Promise.resolve(null);
	}
};

const hostsPrivateRepos = async (knot: string): Promise<boolean> =>
	(await capabilitiesOfHost(knot))?.includes(PRIVATE_REPOS_CAPABILITY) ?? false;

// an older knot ignores createRepo's private flag and makes the repo public
export const requirePrivateRepos = async (knot: string): Promise<void> => {
	const capabilities = await capabilitiesOfHost(knot);
	if (!capabilities?.includes(PRIVATE_REPOS_CAPABILITY))
		throw new PrivateReposUnsupported(knot, capabilities === null);
};

export const offeredKnots = async (
	knots: readonly string[] | Promise<readonly string[]>,
	isPrivate: boolean
): Promise<string[]> => {
	const list = [...(await knots)];
	if (!isPrivate) return list;
	const able = await Promise.all(list.map(hostsPrivateRepos));
	return list.filter((_, index) => able[index]);
};

export const readTarget = async (
	ctx: BobbinContext,
	repoDid: Did,
	fosterUrl?: KnotOrigin | ""
): Promise<KnotOrigin | undefined> => {
	const knot = await resolveRepoKnot(ctx, repoDid);
	if (!knot) return undefined;
	const capabilities = await knotCapabilities(knot);
	return capabilities === null || capabilities.includes(SOCIAL_WRITES_CAPABILITY)
		? knot
		: fosterUrl || knot;
};

export const readTargetFor = (
	bobbinUrl: string | undefined,
	repoDid: Did,
	fosterUrl?: KnotOrigin | ""
): Promise<KnotOrigin | undefined> =>
	bobbinUrl
		? readTarget(createBobbinClient({ serviceUrl: bobbinUrl }), repoDid, fosterUrl)
		: Promise.resolve(undefined);
