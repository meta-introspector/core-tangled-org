import { browser } from "$app/env";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { toResponseError } from "#lib/api/_request.ts";
import { createBobbinClient, ok, sendViewerCookie, withCredentials } from "#lib/api/client.ts";
import { mainSchema as createSessionSchema } from "#lib/api/lexicons/types/org/tangled/temp/viewer/createSession.ts";
import { mainSchema as createTokenSchema } from "#lib/api/lexicons/types/org/tangled/temp/viewer/createToken.ts";
import { mainSchema as deleteSessionSchema } from "#lib/api/lexicons/types/org/tangled/temp/viewer/deleteSession.ts";
import { nsidOf } from "#lib/api/syntax.ts";
import { mintServiceAuth, serviceDidForHost } from "#lib/auth/agent.ts";
import { readActiveDid } from "#lib/auth/accounts.ts";
import type { ViewerClaims } from "#lib/server/viewer.ts";

// bobbin's cookie is http-only on bobbin's host and this is the only sign that it was set
const BOBBIN_VIEWER_KEY = "tangled.bobbinViewer";

export const renewAt = ({ issuedAt, expiresAt }: ViewerClaims): number =>
	issuedAt + (expiresAt - issuedAt) / 2;

const isViewer = (value: unknown): value is ViewerClaims =>
	!!value &&
	typeof (value as ViewerClaims).did === "string" &&
	typeof (value as ViewerClaims).issuedAt === "number" &&
	typeof (value as ViewerClaims).expiresAt === "number";

const credentialedBobbin = (bobbinUrl: string) =>
	createBobbinClient({ serviceUrl: bobbinUrl, fetch: withCredentials(globalThis.fetch) });

// sign in, switch and sign out wait for these calls, and a host that never answers must not
// hang them
const patience = () => AbortSignal.timeout(5_000);

const mint = (agent: OAuthUserAgent, bobbinUrl: string, schema: { nsid: string }) =>
	mintServiceAuth(agent, {
		aud: serviceDidForHost(bobbinUrl),
		lxm: nsidOf(schema.nsid),
		signal: patience()
	});

// a cookie is for one host. bobbin keeps its own for the browser's calls and the web keeps
// one for the pages its server renders, and either can be refused without the other
export const startWebViewer = async (
	agent: OAuthUserAgent,
	bobbinUrl: string
): Promise<ViewerClaims> => {
	const token = await mint(agent, bobbinUrl, createTokenSchema);
	const response = await fetch("/_internal/viewer", {
		method: "POST",
		headers: { "content-type": "application/json" },
		body: JSON.stringify({ token }),
		signal: patience()
	});
	if (!response.ok) throw await toResponseError(response);
	settle("web");
	return (await response.json()) as ViewerClaims;
};

export const loadBobbinViewer = (): ViewerClaims | null => {
	try {
		const value: unknown = JSON.parse(localStorage.getItem(BOBBIN_VIEWER_KEY) ?? "null");
		return isViewer(value) ? value : null;
	} catch {
		return null;
	}
};

// full page loads run browser load() before +layout.svelte builds auth
export const restoreViewerCookie = (): void => {
	const stored = loadBobbinViewer() as (ViewerClaims & { bobbinUrl?: unknown }) | null;
	if (
		stored &&
		typeof stored.bobbinUrl === "string" &&
		stored.did === readActiveDid() &&
		Date.now() < stored.expiresAt
	)
		sendViewerCookie(stored.bobbinUrl);
};

export const startBobbinViewer = async (
	agent: OAuthUserAgent,
	bobbinUrl: string
): Promise<ViewerClaims> => {
	const issuedAt = Date.now();
	const token = await mint(agent, bobbinUrl, createSessionSchema);
	const { expiresAt } = await ok(
		credentialedBobbin(bobbinUrl).xrpc.call(createSessionSchema, {
			headers: { authorization: `Bearer ${token}` },
			signal: patience()
		})
	);
	const viewer = { did: agent.sub, issuedAt, expiresAt: Date.parse(expiresAt) };
	localStorage.setItem(BOBBIN_VIEWER_KEY, JSON.stringify({ ...viewer, bobbinUrl }));
	settle("bobbin");
	return viewer;
};

export type ViewerHalf = "web" | "bobbin";

// a refusal holds until the next sign in, which may bring the grants a mint needs.
// retrying on every page load would spend the account's rate limit on its pds
const REFUSED_KEY = "tangled.viewerRefused";

type Refusals = Record<string, ViewerHalf[]>;

const refusals = (): Refusals => {
	try {
		return (JSON.parse(sessionStorage.getItem(REFUSED_KEY) ?? "null") as Refusals | null) ?? {};
	} catch {
		return {};
	}
};

export const isRefused = (did: string, half: ViewerHalf): boolean =>
	refusals()[did]?.includes(half) ?? false;

export const refuse = (did: string, half: ViewerHalf): void => {
	const all = refusals();
	sessionStorage.setItem(
		REFUSED_KEY,
		JSON.stringify({ ...all, [did]: [...(all[did] ?? []), half] })
	);
};

export const forgetRefusals = (): void => {
	if (browser) sessionStorage.removeItem(REFUSED_KEY);
};

// a clear that didn't get through is tried again on the next page load, until the cookie
// it was for would have run out anyway. only a cookie known to exist is owed one
const CLEARS_KEY = "tangled.viewerClears";

type Clears = Partial<Record<ViewerHalf, number>>;

const owedClears = (): Clears => {
	try {
		return (JSON.parse(localStorage.getItem(CLEARS_KEY) ?? "null") as Clears | null) ?? {};
	} catch {
		return {};
	}
};

const owe = (clears: Clears) => {
	const owed = Object.entries(clears).filter(([, until]) => until > Date.now());
	if (owed.length > 0) localStorage.setItem(CLEARS_KEY, JSON.stringify(Object.fromEntries(owed)));
	else localStorage.removeItem(CLEARS_KEY);
};

// a new cookie replaces the one a clear was owed for
const settle = (half: ViewerHalf) => owe({ ...owedClears(), [half]: 0 });

export const owedHalves = (): ViewerHalf[] => {
	const clears = owedClears();
	return (["web", "bobbin"] as const).filter((half) => (clears[half] ?? 0) > Date.now());
};

export const oweClears = (known: Clears, halves: readonly ViewerHalf[] = ["web", "bobbin"]) => {
	const owed = owedClears();
	for (const half of halves) owed[half] = Math.max(owed[half] ?? 0, known[half] ?? 0);
	owe(owed);
};

export const endViewer = async (
	bobbinUrl: string,
	known: Clears,
	halves: readonly ViewerHalf[] = ["web", "bobbin"]
): Promise<void> => {
	if (halves.includes("bobbin")) localStorage.removeItem(BOBBIN_VIEWER_KEY);
	oweClears(known, halves);
	const clear = {
		web: async () => {
			const response = await fetch("/_internal/viewer", {
				method: "DELETE",
				headers: { "content-type": "application/json" },
				signal: patience()
			});
			if (!response.ok) throw new Error(`viewer ${response.status}`);
		},
		bobbin: () =>
			ok(credentialedBobbin(bobbinUrl).xrpc.call(deleteSessionSchema, { signal: patience() }))
	};
	await Promise.all(
		halves.map((half) =>
			clear[half]().then(
				() => settle(half),
				() => {}
			)
		)
	);
};
