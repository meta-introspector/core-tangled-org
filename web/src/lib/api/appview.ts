import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { mintServiceAuth, serviceDidForHost } from "$lib/auth/agent";
import { buildUrl, toResponseError } from "./_request";
import type { QueryValue, XrpcRequestInit } from "./client";

// This is the authenticated client for the go appview's org.tangled.temp.* xrpc methods.
// Bobbin serves public reads, and the pds serves record writes, without authentication. These
// methods need an atproto service-auth jwt instead: the browser gets a token for each call
// from the user's pds (getServiceAuth). The token is scoped to the method (lxm) and to the
// appview's did (aud). The appview makes sure the issuer's signature is correct, and it also
// makes sure the aud and lxm claims are correct.
export interface AppviewContext {
	readonly serviceUrl: string;
	readonly aud: string;
	readonly agent: OAuthUserAgent;
	readonly fetch: typeof globalThis.fetch;
}

export interface CreateAppviewOptions {
	apiUrl: string;
	agent: OAuthUserAgent;
	fetch?: typeof globalThis.fetch;
}

export const createAppviewClient = ({
	apiUrl,
	agent,
	fetch
}: CreateAppviewOptions): AppviewContext => {
	const serviceUrl = apiUrl.replace(/\/+$/, "");
	// The aud host must match the appview's TANGLED_APPVIEW_HOST value. This is the host that
	// clients use to contact the appview. Both values come from the same url, so they always
	// match.
	const aud = serviceDidForHost(new URL(serviceUrl).host);
	return { serviceUrl, aud, agent, fetch: fetch ?? globalThis.fetch };
};

const authHeader = async (ctx: AppviewContext, nsid: string): Promise<string> => {
	const token = await mintServiceAuth(ctx.agent, { aud: ctx.aud, lxm: nsid });
	return `Bearer ${token}`;
};

export const authedGet = async <T>(
	ctx: AppviewContext,
	nsid: string,
	params?: Record<string, QueryValue>,
	init?: XrpcRequestInit
): Promise<T> => {
	const response = await ctx.fetch(buildUrl(ctx.serviceUrl, nsid, params), {
		headers: {
			accept: "application/json",
			authorization: await authHeader(ctx, nsid),
			...init?.headers
		},
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	// SAFETY: the appview answers each nsid with its declared output, named by the caller in T.
	return (await response.json()) as T;
};

export const authedPost = async <T, TBody>(
	ctx: AppviewContext,
	nsid: string,
	body: TBody,
	init?: XrpcRequestInit
): Promise<T | null> => {
	const response = await ctx.fetch(buildUrl(ctx.serviceUrl, nsid), {
		method: "POST",
		headers: {
			"content-type": "application/json",
			accept: "application/json",
			authorization: await authHeader(ctx, nsid),
			...init?.headers
		},
		body: JSON.stringify(body ?? {}),
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	// most temp procedures return no body (200 with empty payload)
	const text = await response.text();
	// SAFETY: same contract as authedGet — a non-empty body is this nsid's declared output.
	return text ? (JSON.parse(text) as T) : null;
};
