import { ClientResponseError, isXRPCErrorPayload, type XRPCErrorPayload } from "@atcute/client";
import type { BobbinContext, QueryValue, XrpcRequestInit } from "./client";

export const buildUrl = (
	origin: string,
	nsid: string,
	params?: Record<string, QueryValue>
): URL => {
	const url = new URL(`/xrpc/${nsid}`, `${origin}/`);
	if (params) {
		for (const [key, value] of Object.entries(params)) {
			if (value === undefined) continue;
			if (Array.isArray(value)) {
				for (const item of value) url.searchParams.append(key, String(item));
			} else {
				url.searchParams.set(key, String(value));
			}
		}
	}
	return url;
};

// A lexicon's $params type is an interface, so it has no index signature. This function makes
// a plain, string-keyed object from it, so buildUrl can go through the entries.
export const asParams = <T extends Record<string, QueryValue>>(
	params: T
): Record<string, QueryValue> => Object.fromEntries(Object.entries(params));

export const toResponseError = async (response: Response): Promise<ClientResponseError> => {
	let data: XRPCErrorPayload = { error: "XRPCError", message: response.statusText };
	try {
		const body: unknown = await response.json();
		if (isXRPCErrorPayload(body)) data = body;
	} catch {
		// this keeps the status-line fallback error for a body that is not JSON.
	}
	return new ClientResponseError({ status: response.status, headers: response.headers, data });
};

export const jsonGet = async <T>(
	ctx: BobbinContext,
	nsid: string,
	params?: Record<string, QueryValue>,
	init?: XrpcRequestInit
): Promise<T> => {
	const response = await ctx.fetch(buildUrl(ctx.serviceUrl, nsid, params), {
		headers: { accept: "application/json", ...init?.headers },
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	// SAFETY: bobbin answers each nsid with its lexicon-declared output, and the caller
	// names that shape in T. nothing revalidates it here, so a lexicon change shows up
	// as a type error at the call site rather than a throw.
	return (await response.json()) as T;
};

export const jsonPost = async <T, TBody>(
	ctx: BobbinContext,
	nsid: string,
	body: TBody,
	init?: XrpcRequestInit
): Promise<T> => {
	const response = await ctx.fetch(buildUrl(ctx.serviceUrl, nsid), {
		method: "POST",
		headers: {
			"content-type": "application/json",
			accept: "application/json",
			...init?.headers
		},
		body: JSON.stringify(body),
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	// SAFETY: same contract as jsonGet — bobbin returns the lexicon output for this nsid
	// and the caller names it in T.
	return (await response.json()) as T;
};

export const rawGet = async (
	ctx: BobbinContext,
	nsid: string,
	params?: Record<string, QueryValue>,
	init?: XrpcRequestInit
): Promise<Response> => {
	const response = await ctx.fetch(buildUrl(ctx.serviceUrl, nsid, params), {
		headers: init?.headers,
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	return response;
};
