import * as env from "$app/env/private";
import { didOf, knotOf, type KnotOrigin } from "#lib/api/syntax.ts";
import { DEFAULT_POCKET_DID } from "#lib/auth/services.ts";
import type { Did } from "@atcute/lexicons/syntax";
import type { EcPublicJwk } from "#lib/auth/jwk.ts";

// accepts comma-separated entries, ignoring empties
const list = (value: string | undefined): string[] => {
	const raw = value?.trim();
	if (!raw) return [];
	return raw
		.split(",")
		.map((v) => v.trim())
		.filter(Boolean);
};

// accepts "0" to disable a limit; non-numeric values fall back
const limit = (value: string | undefined, fallback: number) => {
	const raw = value?.trim();
	if (!raw) return fallback;
	const parsed = Number(raw);
	return Number.isFinite(parsed) && parsed >= 0 ? parsed : fallback;
};

const flag = (value: string | undefined) =>
	["1", "true"].includes(value?.trim().toLowerCase() ?? "");

const cleanUrl = (value: string | undefined, fallback: string) => {
	const raw = value?.trim() || fallback;
	return raw.replace(/\/+$/, "");
};

const fosterKnotOrigin = (value: string | undefined): KnotOrigin | "" => {
	const raw = value?.trim();
	if (!raw) return "";
	const parsed = URL.parse(raw);
	if (parsed === null || parsed.pathname !== "/")
		throw new Error(
			`FOSTER_KNOT_URL must be a bare origin like https://knot.oyster.cafe, got "${raw}"`
		);
	return knotOf(parsed.host);
};

const liarPdsUrl = (value: string | undefined): string => {
	const raw = cleanUrl(value, "");
	if (!raw) return "";
	const parsed = URL.parse(raw);
	if (parsed === null || (parsed.protocol !== "http:" && parsed.protocol !== "https:"))
		throw new Error(
			`LIAR_PDS_URL must be an http(s) URL like https://liar.tangled.sh, got "${raw}"`
		);
	return raw;
};

export type OAuthClientKey = EcPublicJwk & { kid: string; d: string };

const isClientKey = (key: unknown): key is OAuthClientKey => {
	if (!key || typeof key !== "object") return false;
	const { kty, crv, kid, x, y, d } = key as Record<string, unknown>;
	return (
		kty === "EC" &&
		crv === "P-256" &&
		[kid, x, y, d].every((value) => typeof value === "string" && value !== "")
	);
};

// accepts a jwks object, an array, or a single key without echoing it on error
const oauthClientKeys = (value: string | undefined): OAuthClientKey[] => {
	const raw = value?.trim();
	if (!raw) return [];
	let parsed: unknown = null;
	try {
		parsed = JSON.parse(raw);
	} catch {}
	const keys = Array.isArray(parsed)
		? parsed
		: ((parsed as { keys?: unknown } | null)?.keys ?? [parsed]);
	if (
		!Array.isArray(keys) ||
		keys.length === 0 ||
		!keys.every(isClientKey) ||
		new Set(keys.map((key) => key.kid)).size !== keys.length
	)
		throw new Error("OAUTH_CLIENT_JWKS must hold private P-256 JWKs, each with its own kid");
	return keys.map(({ kty, crv, kid, x, y, d }) => ({ kty, crv, kid, x, y, d }));
};

export type WebConfig = {
	bobbinUrl: string;
	apiUrl: string;
	deliberiUrl: string;
	delegationUrl: string;
	delegationDid: string;
	delegationHandleDomain: string;
	/** the domain user sites are served under, e.g. "tngl.io" */
	sitesDomain: string;
	/** the sites Worker (claims + serving), e.g. "https://sites.tangled.org" */
	sitesUrl: string;
	/** written into markdown as <url>/blob/<did>/<cid> for uploaded images */
	blobUrl: string;
	camoUrl: string;
	avatarUrl: string;
	ogreUrl: string;
	/** the secrets camo and avatar sign with, so neither leaves the server */
	camoSecret: string;
	avatarSecret: string;
	/** the email-did worker and the token it wants, both server-only */
	emailDidUrl: string;
	emailDidToken: string;
	/** where /sitemap.xml comes from when there is no SITEMAP worker binding */
	sitemapUrl: string;
	moderationServiceDid: string;
	pocketServiceDid: Did;
	primaryKnotHostname: string;
	primarySpindleHostname: string;
	turnstileSiteKey: string;
	/** see SSR_DIFF_MAX_BYTES */
	ssrDiffMaxBytes: number;
	/** see UPSTREAM_TIMEOUT_MS */
	upstreamTimeoutMs: number;
	/** see SSR_MAX_IN_FLIGHT and its siblings */
	ssrMaxInFlight: number;
	ssrHeavyMaxInFlight: number;
	ssrQueueMax: number;
	ssrQueueWaitMs: number;
	lookupCacheTtlMs: number;
	hydrantSubscribeUrl: string;
	migratorUrl: string;
	googleSiteVerification: string[];
	/** empty turns the migration off */
	liarPdsUrl: string;
	/** empty turns foster read routing off */
	fosterKnotUrl: KnotOrigin | "";
	/** fakes the liar pds and hydrant's unmark */
	liarMock: boolean;
	/** empty turns analytics off; server-only */
	posthogApiKey: string;
	posthogHost: string;
	posthogEnv: string;
	/** empty turns metrics export off */
	otlpEndpoint: string;
	/** `user:password` */
	otlpAuth: string;
	otlpServiceName: string;
	/** `key=value,key=value`, where cloud run's region comes in */
	otlpResourceAttributes: string;
	/** first key signs new sessions and empty keeps the client public */
	oauthClientKeys: OAuthClientKey[];
	oauthPrivateKeyJwt: boolean;
};

export type PublicWebConfig = Pick<
	WebConfig,
	| "bobbinUrl"
	| "apiUrl"
	| "deliberiUrl"
	| "delegationUrl"
	| "delegationDid"
	| "delegationHandleDomain"
	| "sitesDomain"
	| "sitesUrl"
	| "blobUrl"
	| "moderationServiceDid"
	| "pocketServiceDid"
	| "primaryKnotHostname"
	| "primarySpindleHostname"
	| "turnstileSiteKey"
	| "ssrDiffMaxBytes"
	| "ogreUrl"
	| "migratorUrl"
	| "googleSiteVerification"
	| "liarPdsUrl"
	| "fosterKnotUrl"
	| "liarMock"
> & {
	/** camo has a secret, so markup can route images through it */
	camoEnabled: boolean;
	oauthClientAssertion: boolean;
};

type WebConfigEnv = {
	BOBBIN_URL?: string;
	TANGLED_API_URL?: string;
	API_URL?: string;
	DELIBERI_URL?: string;
	DELEGATION_URL?: string;
	DELEGATION_DID?: string;
	DELEGATION_HANDLE_DOMAIN?: string;
	KNOT_RESOLVER_URL?: string;
	SITES_DOMAIN?: string;
	TANGLED_SITES_URL?: string;
	BLOB_URL?: string;
	CAMO_URL?: string;
	CAMO_SHARED_SECRET?: string;
	AVATAR_URL?: string;
	AVATAR_SHARED_SECRET?: string;
	EMAIL_DID_URL?: string;
	EMAIL_DID_TOKEN?: string;
	SITEMAP_URL?: string;
	OGRE_URL?: string;
	MODERATION_SERVICE_DID?: string;
	POCKET_SERVICE_DID?: string;
	PRIMARY_KNOT?: string;
	PRIMARY_SPINDLE?: string;
	TURNSTILE_SITE_KEY?: string;
	MIGRATOR_URL?: string;
	GOOGLE_SITE_VERIFICATION?: string;
	LIAR_PDS_URL?: string;
	FOSTER_KNOT_URL?: string;
	LIAR_MOCK?: string;
	POSTHOG_API_KEY?: string;
	POSTHOG_HOST?: string;
	POSTHOG_ENV?: string;
	SVFE_OTLP_ENDPOINT?: string;
	SVFE_OTLP_AUTH?: string;
	SVFE_OTLP_SERVICE_NAME?: string;
	OTEL_RESOURCE_ATTRIBUTES?: string;
	OAUTH_CLIENT_JWKS?: string;
	/** flip to private_key_jwt only after OAUTH_CLIENT_JWKS has rolled out to open tabs */
	OAUTH_PRIVATE_KEY_JWT?: string;
	/** diff payloads above this many bytes are not buffered through the ssr
	 * worker; the page refetches them from the browser instead. "0" disables */
	SSR_DIFF_MAX_BYTES?: string;
	/** how long a server side GET waits for an upstream's headers. "0" turns it off */
	UPSTREAM_TIMEOUT_MS?: string;
	/** how many page and data requests one server runs at once, the rest wait or get a 503. unset or "0" lets all in */
	SSR_MAX_IN_FLIGHT?: string;
	/** a smaller budget for tree, blob, raw, commit, history and compare paths. unset or "0" puts them under SSR_MAX_IN_FLIGHT */
	SSR_HEAVY_MAX_IN_FLIGHT?: string;
	/** how many requests may wait for a slot in each budget */
	SSR_QUEUE_MAX?: string;
	/** how long a request waits for a slot before its 503 */
	SSR_QUEUE_WAIT_MS?: string;
	/** how long a server keeps handle and repo name lookups for every request. "0" turns it off */
	LOOKUP_CACHE_TTL_MS?: string;
	/** the hydrant jetstream whose identity and repo events drop those lookups early */
	HYDRANT_SUBSCRIBE_URL?: string;
};

export const resolveConfig = (values: WebConfigEnv): WebConfig => ({
	bobbinUrl: cleanUrl(values.BOBBIN_URL, "http://127.0.0.1:8090"),
	apiUrl: cleanUrl(values.TANGLED_API_URL ?? values.API_URL, "http://127.0.0.1:8080"),
	deliberiUrl: cleanUrl(values.DELIBERI_URL, "https://notifs-dev.tangled.network"),
	delegationUrl: cleanUrl(values.DELEGATION_URL, ""),
	delegationDid: values.DELEGATION_DID?.trim() ?? "",
	delegationHandleDomain: values.DELEGATION_HANDLE_DOMAIN?.trim().toLowerCase() ?? "",
	sitesDomain: values.SITES_DOMAIN?.trim() || "tngl.io",
	sitesUrl: cleanUrl(values.TANGLED_SITES_URL, "https://sites.tangled.org"),
	blobUrl: cleanUrl(values.BLOB_URL, "https://tangled.org"),
	camoUrl: cleanUrl(values.CAMO_URL, "https://camo.tangled.sh"),
	avatarUrl: cleanUrl(values.AVATAR_URL, "https://avatar.tangled.sh"),
	ogreUrl: cleanUrl(values.OGRE_URL, "https://ogre.tangled.network"),
	migratorUrl: cleanUrl(values.MIGRATOR_URL, "https://migrator.tangled.sh"),
	camoSecret: values.CAMO_SHARED_SECRET?.trim() ?? "",
	avatarSecret: values.AVATAR_SHARED_SECRET?.trim() ?? "",
	emailDidUrl: cleanUrl(values.EMAIL_DID_URL, ""),
	emailDidToken: values.EMAIL_DID_TOKEN?.trim() ?? "",
	sitemapUrl: cleanUrl(values.SITEMAP_URL, ""),
	moderationServiceDid: values.MODERATION_SERVICE_DID?.trim() ?? "",
	pocketServiceDid: didOf(values.POCKET_SERVICE_DID?.trim() || DEFAULT_POCKET_DID),
	primaryKnotHostname: values.PRIMARY_KNOT?.trim() ?? "knot1.tangled.sh",
	primarySpindleHostname: values.PRIMARY_SPINDLE?.trim() ?? "spindle.tangled.sh",
	turnstileSiteKey: values.TURNSTILE_SITE_KEY?.trim() ?? "",
	ssrDiffMaxBytes: limit(values.SSR_DIFF_MAX_BYTES, 5 * 1024 * 1024),
	upstreamTimeoutMs: limit(values.UPSTREAM_TIMEOUT_MS, 15_000),
	ssrMaxInFlight: limit(values.SSR_MAX_IN_FLIGHT, 0),
	ssrHeavyMaxInFlight: limit(values.SSR_HEAVY_MAX_IN_FLIGHT, 0),
	ssrQueueMax: limit(values.SSR_QUEUE_MAX, 64),
	ssrQueueWaitMs: limit(values.SSR_QUEUE_WAIT_MS, 1_000),
	lookupCacheTtlMs: limit(values.LOOKUP_CACHE_TTL_MS, 60_000),
	hydrantSubscribeUrl: cleanUrl(
		values.HYDRANT_SUBSCRIBE_URL,
		"wss://index.tangled.network/subscribe"
	),
	googleSiteVerification: list(values.GOOGLE_SITE_VERIFICATION),
	liarPdsUrl: liarPdsUrl(values.LIAR_PDS_URL),
	fosterKnotUrl: fosterKnotOrigin(values.FOSTER_KNOT_URL),
	liarMock: flag(values.LIAR_MOCK),
	posthogApiKey: values.POSTHOG_API_KEY?.trim() ?? "",
	posthogHost: cleanUrl(values.POSTHOG_HOST, "https://eu.i.posthog.com"),
	posthogEnv: values.POSTHOG_ENV?.trim() || "dev",
	otlpEndpoint: cleanUrl(values.SVFE_OTLP_ENDPOINT, ""),
	otlpAuth: values.SVFE_OTLP_AUTH?.trim() ?? "",
	otlpServiceName: values.SVFE_OTLP_SERVICE_NAME?.trim() || "svfe",
	otlpResourceAttributes: values.OTEL_RESOURCE_ATTRIBUTES?.trim() ?? "",
	oauthClientKeys: oauthClientKeys(values.OAUTH_CLIENT_JWKS),
	oauthPrivateKeyJwt: flag(values.OAUTH_PRIVATE_KEY_JWT)
});

// every declared variable is present on $app/env/private, unset ones as undefined:
// keep only the set ones, so they don't mask a platform binding of the same name
const processEnv = (): WebConfigEnv =>
	Object.fromEntries(Object.entries(env).filter(([, value]) => value !== undefined));

// process env takes precedence over platform bindings in dev
export const getConfig = (platform?: App.Platform): WebConfig =>
	resolveConfig({
		...((platform?.env as WebConfigEnv | undefined) ?? {}),
		...processEnv()
	});

// listed one by one, so anything new in WebConfig stays private until it is
// named here
export const getPublicConfig = (platform?: App.Platform): PublicWebConfig => {
	const config = getConfig(platform);
	return {
		bobbinUrl: config.bobbinUrl,
		apiUrl: config.apiUrl,
		deliberiUrl: config.deliberiUrl,
		delegationUrl: config.delegationUrl,
		delegationDid: config.delegationDid,
		delegationHandleDomain: config.delegationHandleDomain,
		sitesDomain: config.sitesDomain,
		sitesUrl: config.sitesUrl,
		blobUrl: config.blobUrl,
		moderationServiceDid: config.moderationServiceDid,
		pocketServiceDid: config.pocketServiceDid,
		primaryKnotHostname: config.primaryKnotHostname,
		primarySpindleHostname: config.primarySpindleHostname,
		turnstileSiteKey: config.turnstileSiteKey,
		ssrDiffMaxBytes: config.ssrDiffMaxBytes,
		ogreUrl: config.ogreUrl,
		migratorUrl: config.migratorUrl,
		googleSiteVerification: config.googleSiteVerification,
		liarPdsUrl: config.liarPdsUrl,
		fosterKnotUrl: config.fosterKnotUrl,
		liarMock: config.liarMock,
		camoEnabled: config.camoSecret !== "",
		oauthClientAssertion: config.oauthClientKeys.length > 0
	};
};
