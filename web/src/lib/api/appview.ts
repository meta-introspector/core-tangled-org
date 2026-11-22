import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { serviceDidForHost } from "#lib/auth/agent.ts";
import { buildUrl, toResponseError } from "#lib/api/_request.ts";
import { withServiceAuth, type QueryValue, type XrpcRequestInit } from "#lib/api/client.ts";
import { serviceAudience } from "#lib/auth/services.ts";
import type { AtprotoAudience } from "@atcute/lexicons/syntax";
import type { Nsid } from "#lib/api/syntax.ts";
import type { Fetch } from "#lib/fetch.ts";

export interface AppviewContext {
	readonly serviceUrl: string;
	readonly aud: AtprotoAudience;
	readonly agent: OAuthUserAgent;
	readonly fetch: Fetch;
}

export interface CreateAppviewOptions {
	apiUrl: string;
	agent: OAuthUserAgent;
	fetch?: Fetch;
}

export const createServiceContext = (
	service: "deliberi" | "sites",
	url: string,
	agent: OAuthUserAgent,
	fetch: Fetch = globalThis.fetch
): AppviewContext => {
	const serviceUrl = url.replace(/\/+$/, "");
	return {
		serviceUrl,
		aud: serviceAudience(service, serviceDidForHost(serviceUrl)),
		agent,
		fetch: withServiceAuth(fetch, agent, serviceUrl, service)
	};
};

export const createAppviewClient = ({
	apiUrl,
	agent,
	fetch
}: CreateAppviewOptions): AppviewContext => createServiceContext("sites", apiUrl, agent, fetch);

export const authedGet = async <T>(
	ctx: AppviewContext,
	nsid: Nsid,
	params?: Record<string, QueryValue>,
	init?: XrpcRequestInit
): Promise<T> => {
	const response = await ctx.fetch(buildUrl(ctx.serviceUrl, nsid, params), {
		headers: {
			accept: "application/json",
			...init?.headers
		},
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	return (await response.json()) as T;
};

export const authedPost = async <T>(
	ctx: AppviewContext,
	nsid: Nsid,
	body: unknown,
	init?: XrpcRequestInit
): Promise<T | null> => {
	const response = await ctx.fetch(buildUrl(ctx.serviceUrl, nsid), {
		method: "POST",
		headers: {
			"content-type": "application/json",
			accept: "application/json",
			...init?.headers
		},
		body: JSON.stringify(body ?? {}),
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	// most temp procedures return no body (200 with empty payload)
	const text = await response.text();
	return text ? (JSON.parse(text) as T) : null;
};
