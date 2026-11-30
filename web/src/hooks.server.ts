import { isDid, isHandle } from "@atcute/lexicons/syntax";
import errorTemplate from "./error.html?raw";
import { building } from "$app/env";
import { isHttpError, isRedirect, redirect, type RequestEvent } from "@sveltejs/kit";
import type { Handle, HandleFetch, HandleServerError, ServerInit } from "@sveltejs/kit/hooks";
import { Agent, Client, Pool, setGlobalDispatcher } from "undici";
import { ClientResponseError, createBobbinClient } from "#lib/api/client.ts";
import { httpErrorBody } from "#lib/api/load.ts";
import { resolveActor } from "#lib/api/actorIdentity.ts";
import { profileIdentifier } from "#lib/api/identity.ts";
import { FULL_HASH_RE } from "#lib/api/rawCommit.ts";
import { admit } from "#lib/server/admission.ts";
import { signAvatarSrcs } from "#lib/server/avatar.ts";
import { errorPage, stampPage } from "#lib/server/page.ts";
import { startFeaturePreviews } from "#lib/server/featurePreviews.ts";
import { getConfig, type WebConfig } from "#lib/server/config.ts";
import { resolveRepoViewFromParams } from "#lib/server/repo.ts";
import { VIEWER_HEADER, viewerToken } from "#lib/server/viewer.ts";
import { startLookups } from "#lib/server/lookupEvents.ts";
import {
	recordUpstream,
	requestFinished,
	requestStarted,
	startMetrics,
	upstreamHost
} from "#lib/server/metrics.ts";
import { setBlobUrl } from "#lib/markup/paths.ts";
import { decodeOrEmpty } from "#lib/uri.ts";
import { isPublicRequest } from "#lib/publicFetch.ts";

// node's fetch hands back the body decoded but keeps these, which would make the
// browser decode it again
const passThrough = (res: Response) => {
	const headers = new Headers(res.headers);
	headers.delete("content-encoding");
	headers.delete("content-length");
	return new Response(res.body, { status: res.status, headers });
};

// set on every response the app renders, unless a route set its own. none of them changes
// what a page may load or run: nosniff only stops a script or stylesheet served under the
// wrong type, the referrer policy is the browsers' default spelled out, and the frame
// rules refuse being framed (nothing frames the app, and an embedded tangled page could
// otherwise be clickjacked into a star, fork or settings change). a full content policy
// and hsts need their own rollout
const SECURITY_HEADERS: [string, string][] = [
	["x-content-type-options", "nosniff"],
	["referrer-policy", "strict-origin-when-cross-origin"],
	["x-frame-options", "DENY"],
	["content-security-policy", "frame-ancestors 'none'"]
];

const SHA_REF_ROUTE_RE =
	/^\/[^/]+\/[^/]+\/(?:blob|tree|raw|commit|commits|history)\/([^/]+)(?:\/|$)/;

const isPinnedCommitPath = (pathname: string): boolean => {
	const match = SHA_REF_ROUTE_RE.exec(pathname);
	if (!match) return false;
	const ref = decodeOrEmpty(match[1]).replace(/\.(?:diff|patch)$/, "");
	return FULL_HASH_RE.test(ref);
};

const withHeaders = (res: Response, headers: [string, string][]): Response => {
	if (headers.length === 0) return res;
	try {
		for (const [name, value] of headers) res.headers.set(name, value);
		return res;
	} catch {
		// an upstream fetch's response handed back as is has immutable headers
		const copy = new Response(res.body, res);
		for (const [name, value] of headers) copy.headers.set(name, value);
		return copy;
	}
};

const withResponseHeaders = (res: Response, pathname: string): Response => {
	const extra: [string, string][] = isPinnedCommitPath(pathname)
		? [...SECURITY_HEADERS, ["x-robots-tag", "noindex, nofollow"]]
		: SECURITY_HEADERS;
	return withHeaders(
		res,
		extra.filter(([name]) => !res.headers.has(name))
	);
};

// a signed-in page may show private repos, some of them streamed in after the headers
// went out. a route that set its own caching keeps it unless bobbin said it was personal
const withViewerCaching = (res: Response, event: RequestEvent): Response =>
	event.locals.bobbinNoStore || (viewerToken(event) !== null && !res.headers.has("cache-control"))
		? withHeaders(res, [["cache-control", "private, no-store"]])
		: res;

const pageResponse = (res: Response, event: RequestEvent): Response =>
	withResponseHeaders(withViewerCaching(res, event), event.url.pathname);

const firstSegment = (url: URL) => /^\/([^/]*)(.*)$/.exec(url.pathname) ?? [];

// links from the old appview: /tangled.sh/x means /tangled.org/x, and a handle
// may be written with a leading @
const legacyRedirect = (url: URL): Response | undefined => {
	const [, first = "", rest = ""] = firstSegment(url);
	const segment = first.replace(/^%40/i, "@");
	const redirect = (status: number, handle: string) =>
		new Response(null, { status, headers: { location: `/${handle}${rest}${url.search}` } });
	if (segment === "tangled.sh" || segment === "@tangled.sh") return redirect(301, "tangled.org");
	if (segment.startsWith("@") && isHandle(segment.slice(1)))
		return redirect(302, segment.slice(1));
	return undefined;
};

// a repo did permalink goes to the repo's url with whatever path follows, even one no
// route matches. data requests need kit's redirect, which already sends no-store
const repoDidRedirect = async (event: RequestEvent): Promise<Response | undefined> => {
	const [, first = "", rest = ""] = firstSegment(event.url);
	// kit answers a malformed uri with a 400 once it routes, so don't throw before that
	const did = decodeOrEmpty(first);
	// git clones the permalink, that route sends it to the knot in one hop
	if (!isDid(did) || event.route.id === "/[handle]/info/refs") return;
	if (event.route.id === "/[handle]" && !event.isDataRequest) return;
	const ctx = createBobbinClient({ serviceUrl: getConfig().bobbinUrl, fetch: event.fetch });
	const resolved = await resolveActor(ctx, did).catch(() => null);
	if (!resolved?.repo) return;
	const owner = profileIdentifier(resolved.actor.handle, resolved.actor.did);
	const location = `/${owner}/${resolved.repo.value.declaration.name}${rest}${event.url.search}`;
	if (event.isDataRequest) redirect(307, location);
	return new Response(null, { status: 307, headers: { location } });
};

// our own services get a few shared http/2 connections instead of one per call in flight.
// undici only multiplexes up to pipelining streams per connection
export const upstreamPool =
	(ours: ReadonlySet<string>) => (origin: string | URL, options: Pool.Options) =>
		ours.has(new URL(origin).origin)
			? new Pool(origin, { ...options, allowH2: true, connections: 8, pipelining: 100 })
			: new Pool(origin, { ...options, allowH2: true, factory: multiplexOverH2Only });

// null brings back undici's per protocol default, which the constructor overwrites with 1:
// as many streams as the server allows over http/2, one request at a time over http/1.1.
// knots and pdses sit behind whatever their owners chose and may not survive pipelining
const multiplexOverH2Only = (origin: URL, options: object) => {
	const client = new Client(origin, options);
	client.pipelining = null as unknown as number;
	return client;
};

const ownOrigins = (config: WebConfig): ReadonlySet<string> =>
	new Set(
		[
			config.bobbinUrl,
			config.deliberiUrl,
			config.delegationUrl,
			config.migratorUrl,
			config.emailDidUrl,
			config.sitemapUrl,
			config.ogreUrl,
			config.sitesUrl
		]
			.filter(Boolean)
			.map((url) => new URL(url).origin)
	);

let ours: ReadonlySet<string> = new Set();

export const init: ServerInit = () => {
	// prerendering the busy page runs init too, with no services to subscribe to
	if (building) return;
	const config = getConfig();
	ours = ownOrigins(config);
	setGlobalDispatcher(new Agent({ factory: upstreamPool(ours) }));
	startLookups(config);
	startMetrics(config);
	startFeaturePreviews();
};

// a stalled upstream would hold the page and an instance's request slot until cloud run
// gives up at 300 s. only the wait for headers is bounded. big bodies still stream
const boundedFetch = async (
	{ event, request, fetch }: Parameters<HandleFetch>[0],
	onTimeout: () => void
) => {
	const { upstreamTimeoutMs } = getConfig();
	if (new URL(request.url).origin !== event.url.origin) {
		// kit adds visitor cookies to subdomain requests after this hook
		request = new Request(request, { credentials: "omit" });
		request.headers.delete("cookie");
	}
	if (request.method !== "GET" || upstreamTimeoutMs === 0) return fetch(request);
	const timeout = new AbortController();
	const timer = setTimeout(() => timeout.abort(), upstreamTimeoutMs);
	try {
		return await fetch(
			new Request(request, { signal: AbortSignal.any([request.signal, timeout.signal]) })
		);
	} catch (error) {
		if (timeout.signal.aborted) {
			onTimeout();
			const url = new URL(request.url);
			console.warn(
				`[hooks.server] ${url.host}${url.pathname} gave no answer in ${upstreamTimeoutMs} ms`
			);
		}
		throw error;
	} finally {
		clearTimeout(timer);
	}
};

// only our own server says who the viewer is, never a header the browser sent
const withViewer = (request: Request, token: string | null): Request => {
	if (!token && !request.headers.has(VIEWER_HEADER)) return request;
	const next = new Request(request);
	next.headers.delete(VIEWER_HEADER);
	if (token) next.headers.set(VIEWER_HEADER, token);
	return next;
};

// kit's fetch hands every cookie the browser sent us to a subdomain, and api.tangled.org is
// one. workerd ignores a request's credentials, so these skip kit's fetch instead
const onSubdomain = (url: URL, page: URL) =>
	url.hostname !== page.hostname && `.${url.hostname}`.endsWith(`.${page.hostname}`);

const isBobbin = (url: URL) => url.origin === new URL(getConfig().bobbinUrl).origin;

export const handleFetch: HandleFetch = async (input) => {
	const startedAt = performance.now();
	const url = new URL(input.request.url);
	const host = upstreamHost(url, ours);
	const toBobbin = isBobbin(url);
	const publicOnly = isPublicRequest(input.request);
	const token = toBobbin && !publicOnly ? viewerToken(input.event) : null;
	const request = toBobbin || publicOnly ? withViewer(input.request, token) : input.request;
	// a cross-origin spindle can use origin to decide whether to send cors headers
	if (publicOnly && url.origin !== input.event.url.origin && !request.headers.has("origin"))
		request.headers.set("origin", input.event.url.origin);
	const fetch =
		publicOnly || (toBobbin && onSubdomain(url, input.event.url))
			? globalThis.fetch
			: input.fetch;
	let timedOut = false;
	try {
		const response = await boundedFetch({ ...input, request, fetch }, () => (timedOut = true));
		if (toBobbin && /\b(no-store|private)\b/i.test(response.headers.get("cache-control") ?? ""))
			input.event.locals.bobbinNoStore = true;
		recordUpstream(host, "ok", response.status, startedAt);
		return response;
	} catch (error) {
		recordUpstream(host, timedOut ? "timeout" : "error", undefined, startedAt);
		throw error;
	}
};

export const handleError: HandleServerError = ({ kind, error, issues }) => {
	if (kind === "validation") {
		console.error("Remote function schema validation failed:", issues);
		return;
	}
	if (kind !== "unknown") return;
	console.error(error);
	if (error instanceof ClientResponseError) {
		return httpErrorBody(error);
	}
	if (error instanceof DOMException && error.name === "AbortError") {
		return {
			status: 504,
			message: "A service this page needs took too long to respond. Try again in a moment."
		};
	}
};

const serve: Handle = async ({ event, resolve }) => {
	setBlobUrl(getConfig().blobUrl);
	const legacy = legacyRedirect(event.url);
	if (legacy) return legacy;
	// private repo redirects put the name in location and need no-store
	const permalink = await repoDidRedirect(event);
	if (permalink) return pageResponse(permalink, event);

	// Keep bobbin off the public network. In Cloudflare this is a Worker
	// service binding; the browser only ever sees the web origin.
	if (event.url.pathname === "/xrpc" || event.url.pathname.startsWith("/xrpc/")) {
		const bobbin = event.platform?.env?.BOBBIN;
		if (bobbin) {
			const upstream = new URL(event.request.url);
			upstream.hostname = "bobbin.internal";
			return bobbin.fetch(withViewer(new Request(upstream, event.request), null));
		}
	}

	if (event.url.pathname === "/sitemap.xml" || event.url.pathname.startsWith("/sitemaps/")) {
		const sitemap = event.platform?.env?.SITEMAP;
		if (sitemap) {
			const upstream = new URL(event.request.url);
			upstream.hostname = "sitemap.internal";
			return sitemap.fetch(new Request(upstream, event.request));
		}
		const { sitemapUrl } = getConfig();
		if (sitemapUrl) {
			return passThrough(
				await fetch(`${sitemapUrl}${event.url.pathname}${event.url.search}`)
			);
		}
		console.warn("[hooks.server] no SITEMAP binding or SITEMAP_URL; sitemap request unhandled");
	}

	const route = event.route.id;
	const repoSettings = "/[handle]/[repo]/settings";
	// with ssr = false kit skips server loads for the html shell, but not for __data.json
	if (!event.isDataRequest && (route === repoSettings || route?.startsWith(`${repoSettings}/`))) {
		try {
			await resolveRepoViewFromParams(event, getConfig(event.platform));
		} catch (cause) {
			if (!isHttpError(cause)) throw cause;
			return pageResponse(
				errorPage(errorTemplate, event.request, cause.status, cause.body),
				event
			);
		}
	}

	const config = getConfig();

	const response = await resolve(event, {
		// the prerendered busy page keeps its markers, a shed fills them per request
		transformPageChunk: ({ html }) => {
			if (building) return html;
			// the saved theme goes onto <html> so the first paint is already right
			const page = stampPage(html, event.request, config);
			return config.avatarSecret
				? signAvatarSrcs(page, config.avatarUrl, config.avatarSecret)
				: page;
		},
		// sveltekit blocks atcute fetch handler from reading headers
		// because it assumes backend APIs might return sensitive headers.
		// this happens when during CSR we run a fetch that was the same
		// as one ran during SSR, so sveltekit tries to give that fetch
		// the data we already had.
		// so we allow these headers to have atcute function properly.
		filterSerializedResponseHeaders(name) {
			return name === "content-type" || name === "content-length";
		}
	});
	return pageResponse(response, event);
};

// counted to the response, not to the end of its body
export const handle: Handle = async (input) => {
	const startedAt = performance.now();
	requestStarted();
	let status = 500;
	try {
		const response = await admit(input.event, getConfig(), () => serve(input));
		status = response.status;
		return response;
	} catch (error) {
		if (isHttpError(error) || isRedirect(error)) status = error.status;
		throw error;
	} finally {
		requestFinished(input.event.route.id ?? "unmatched", status, startedAt);
	}
};
