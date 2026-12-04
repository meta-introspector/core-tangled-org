import { Client, simpleFetchHandler } from "@atcute/client";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { isNsid, type Did } from "@atcute/lexicons/syntax";
import { MissingGrant, mintServiceAuth, serviceDidForHost } from "#lib/auth/agent.ts";
import { hasPinnedRpc } from "#lib/auth/scopes.ts";
import {
	DEFAULT_POCKET_DID,
	privateNotificationMethods,
	rpcServices,
	serviceAudience
} from "#lib/auth/services.ts";
import { didOf, nsidOf, type Nsid } from "#lib/api/syntax.ts";
import { normalizeHandle } from "#lib/handle.ts";
import type { Fetch } from "#lib/fetch.ts";

export { ClientResponseError, isXRPCErrorPayload, ok } from "@atcute/client";
export type { XRPCErrorPayload } from "@atcute/client";

// generated lexicons register ambient types; don't import the barrel at runtime.

export interface BobbinContext {
	readonly xrpc: Client;
	readonly serviceUrl: string;
	readonly fetch: Fetch;
}

export interface CreateBobbinOptions {
	serviceUrl: string;
	fetch?: Fetch;
	agent?: OAuthUserAgent;
	fixedService?: "bobbin" | "deliberi" | "migrator" | "sites";
	pocketServiceDid?: Did;
	/** off for bodies with no handles that must keep streaming, see withNormalizedHandles */
	normalizeHandles?: boolean;
}

export const nsidFromUrl = (input: RequestInfo | URL): Nsid | null => {
	const href = input instanceof Request ? input.url : String(input);
	let pathname: string;
	try {
		pathname = new URL(href).pathname;
	} catch {
		return null;
	}
	const [, prefix, nsid, ...rest] = pathname.split("/");
	return prefix === "xrpc" && nsid && rest.length === 0 && isNsid(nsid) ? nsidOf(nsid) : null;
};

// pocket keys stored preferences by the token's `aud`
// left off PREFERENCES_LXMS because the invite page prompts for everything in it
const POCKET_RECORD_LXMS: readonly Nsid[] = [
	nsidOf("com.bad-example.pocket.getRecord"),
	nsidOf("com.bad-example.pocket.putRecord"),
	nsidOf("com.bad-example.pocket.deleteRecord")
];
const POCKET_GET_PREFERENCES = nsidOf("com.bad-example.pocket.getPreferences");
const POCKET_PUT_PREFERENCES = nsidOf("com.bad-example.pocket.putPreferences");
export const RECENTS_PREF = "org.tangled.temp.actor.defs#recentsPref";
export const MENTION_HISTORY_PREF = "org.tangled.temp.actor.defs#mentionHistoryPref";
export const PRIVATE_KNOTS_PREF = "org.tangled.temp.actor.defs#privateKnotsPref";

export const PREFERENCES_LXMS = Object.keys(rpcServices)
	.filter((lxm) => rpcServices[lxm] === "pocket")
	.map(nsidOf)
	.filter((lxm) => !POCKET_RECORD_LXMS.includes(lxm));

const canProxy = (lxm: Nsid, body: BodyInit | null | undefined): boolean => {
	// even a caller asking for public prefs gets the whole list
	if (POCKET_RECORD_LXMS.includes(lxm) || lxm === POCKET_GET_PREFERENCES) return false;
	if (lxm !== POCKET_PUT_PREFERENCES) return true;
	// any edit can send back private preferences along with the public ones
	if (typeof body !== "string") return false;
	try {
		const { preferences } = JSON.parse(body) as { preferences?: unknown };
		return (
			Array.isArray(preferences) &&
			preferences.every(
				(pref: unknown) =>
					pref !== null &&
					typeof pref === "object" &&
					"$type" in pref &&
					typeof pref.$type === "string" &&
					pref.$type !== PRIVATE_KNOTS_PREF &&
					pref.$type !== RECENTS_PREF &&
					pref.$type !== MENTION_HISTORY_PREF
			)
		);
	} catch {
		return false;
	}
};

export const withServiceAuth = (
	base: Fetch,
	agent: OAuthUserAgent,
	origin: string,
	fixedService?: CreateBobbinOptions["fixedService"],
	pocketServiceDid = DEFAULT_POCKET_DID
): Fetch => {
	return async (input, init) => {
		const lxm = nsidFromUrl(input);
		if (!lxm) return base(input, init);

		const service = rpcServices[lxm];
		const isPocket = service === "pocket";
		if (
			fixedService &&
			(!service || (service !== fixedService && !(fixedService === "bobbin" && isPocket)))
		)
			return base(input, init);
		const did = isPocket ? didOf(pocketServiceDid) : serviceDidForHost(origin);
		const proxy = fixedService && service ? serviceAudience(service, did) : undefined;
		const privateNotification =
			fixedService === "deliberi" && privateNotificationMethods.has(lxm);
		const notificationAudience = privateNotification ? serviceAudience("deliberi", did) : null;
		const scope = agent.session?.token.scope ?? "";
		if (notificationAudience && !hasPinnedRpc(scope, lxm, notificationAudience))
			throw new MissingGrant(lxm, notificationAudience);
		const aud = notificationAudience ?? (isPocket ? serviceAudience("pocket", did) : did);
		const headers = new Headers(init?.headers);
		if (
			proxy &&
			!privateNotification &&
			hasPinnedRpc(scope, lxm, proxy) &&
			canProxy(lxm, init?.body)
		) {
			const url = new URL(input instanceof Request ? input.url : input);
			headers.set("atproto-proxy", proxy);
			return agent.handle(url.pathname + url.search, { ...init, headers });
		}
		const token = await mintServiceAuth(agent, {
			aud,
			lxm,
			...(init?.signal && { signal: init.signal })
		});
		headers.set("authorization", `Bearer ${token}`);
		return base(input, { ...init, headers });
	};
};

// the handles the ui shows come out of bobbin as a `handle` field somewhere in a json
// body, so normalizing them here covers the views at once. it buffers the body, so
// non-json (patches, archives, blobs) passes through, and git reads opt out
export const withNormalizedHandles = (base: Fetch): Fetch => {
	return async (input, init) => {
		const response = await base(input, init);
		if (!response.headers.get("content-type")?.includes("application/json")) return response;
		const text = await response.text();
		if (!text.includes('"handle"')) return new Response(text, response);
		const body = JSON.stringify(
			JSON.parse(text, (key, value: unknown) =>
				key === "handle" && typeof value === "string" ? normalizeHandle(value) : value
			)
		);
		// the body is decoded and rewritten, so the wire's encoding and length no longer apply
		const headers = new Headers(response.headers);
		headers.delete("content-encoding");
		headers.delete("content-length");
		return new Response(body, {
			status: response.status,
			statusText: response.statusText,
			headers
		});
	};
};

// off until bobbin has set its viewer cookie, because a credentialed call fails outright
// against a `*` cors answer
let credentialedOrigin: string | null = null;

export const sendViewerCookie = (serviceUrl: string | null): void => {
	credentialedOrigin = serviceUrl && new URL(serviceUrl).origin;
};

export const withCredentials =
	(base: Fetch): Fetch =>
	(input, init) =>
		base(input, { ...init, credentials: "include" });

// for a call to bobbin that doesn't go through createBobbinClient
export const viewerCredentials = (url: string): RequestCredentials | undefined =>
	URL.parse(url)?.origin === credentialedOrigin ? "include" : undefined;

const withViewerCookie =
	(base: Fetch, serviceUrl: string): Fetch =>
	(input, init) =>
		viewerCredentials(serviceUrl) ? withCredentials(base)(input, init) : base(input, init);

export const createBobbinClient = ({
	serviceUrl,
	fetch,
	agent,
	fixedService,
	pocketServiceDid,
	normalizeHandles = true
}: CreateBobbinOptions): BobbinContext => {
	const origin = serviceUrl.replace(/\/+$/, "");
	const rawFetch = withViewerCookie(fetch ?? globalThis.fetch, origin);
	const authenticated = agent
		? withServiceAuth(rawFetch, agent, origin, fixedService, pocketServiceDid)
		: rawFetch;
	const boundFetch = normalizeHandles ? withNormalizedHandles(authenticated) : authenticated;
	const xrpc = new Client({
		handler: simpleFetchHandler({
			service: origin,
			fetch: boundFetch as typeof globalThis.fetch
		})
	});
	return { xrpc, serviceUrl: origin, fetch: boundFetch };
};

export const createAuthenticatedBobbinClient = (
	{ bobbinUrl, pocketServiceDid }: { bobbinUrl: string; pocketServiceDid?: Did },
	agent: OAuthUserAgent
): BobbinContext =>
	createBobbinClient({ serviceUrl: bobbinUrl, agent, fixedService: "bobbin", pocketServiceDid });

export type QueryValue = string | number | boolean | readonly (string | number)[] | undefined;

export interface XrpcRequestInit {
	signal?: AbortSignal;
	headers?: HeadersInit;
}
