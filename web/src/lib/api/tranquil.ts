import { ClientResponseError, isXRPCErrorPayload, type XRPCErrorPayload } from "@atcute/client";
import * as v from "@atcute/lexicons/validations";
import type { Did, Handle } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import type { QueryValue, XrpcRequestInit } from "$lib/api/client";

// Tranquil owns these schemas, so we declare the wire shapes we depend on here
// rather than vendoring its lexicons.
export const CREATE_DELEGATE_NSID = "farm.tranquil.delegation.createAccount";
export const LIST_DELEGATES_NSID = "farm.tranquil.delegation.listControlledAccounts";
// Tranquil's HTTP routes differ from its service-auth method bindings.
export const LIST_DELEGATES_ENDPOINT = "_delegation.listControlledAccounts";
export const CREATE_DELEGATE_ENDPOINT = "_delegation.createDelegatedAccount";

const delegatedAccountSchema = v.object({
	did: v.didString(),
	grantedAt: v.datetimeString(),
	grantedScopes: v.string(),
	handle: v.optional(v.handleString())
});

export const listDelegatesSchema = v.object({
	get accounts() {
		return v.array(delegatedAccountSchema);
	}
});

export interface DelegatedAccountInfo extends v.InferInput<typeof delegatedAccountSchema> {}

export interface CreateDelegatedAccountInput {
	/** Full handle or local handle prefix. */
	handle: string;
	/** Scopes granted to the initial controller. */
	controllerScopes: string;
	email?: string;
}

export interface CreateDelegatedAccountOutput {
	did: Did;
	handle: Handle;
}

const buildPath = (nsid: string, params?: Record<string, QueryValue>): string => {
	let search = "";
	if (params) {
		const searchParams = new URLSearchParams();
		for (const [key, value] of Object.entries(params)) {
			if (value === undefined) continue;
			if (Array.isArray(value)) {
				for (const item of value) searchParams.append(key, String(item));
			} else {
				searchParams.set(key, String(value));
			}
		}
		const qs = searchParams.toString();
		if (qs) search = `?${qs}`;
	}
	return `/xrpc/${nsid}${search}`;
};

const toResponseError = async (response: Response): Promise<ClientResponseError> => {
	let data: XRPCErrorPayload = { error: "XRPCError", message: response.statusText };
	try {
		const body: unknown = await response.json();
		if (isXRPCErrorPayload(body)) data = body;
	} catch {
		// keeps the status-line fallback for non-json bodies
	}
	return new ClientResponseError({ status: response.status, headers: response.headers, data });
};

const tranquilGet = async <T>(
	agent: OAuthUserAgent,
	nsid: string,
	params?: Record<string, QueryValue>,
	init?: XrpcRequestInit
): Promise<T> => {
	const headers = new Headers(init?.headers);
	if (!headers.has("accept")) headers.set("accept", "application/json");

	const response = await agent.handle(buildPath(nsid, params), {
		headers,
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	return (await response.json()) as T;
};

const tranquilPost = async <T>(
	agent: OAuthUserAgent,
	nsid: string,
	body?: unknown,
	init?: XrpcRequestInit
): Promise<T> => {
	const headers = new Headers(init?.headers);
	if (!headers.has("content-type")) headers.set("content-type", "application/json");
	if (!headers.has("accept")) headers.set("accept", "application/json");

	const response = await agent.handle(buildPath(nsid), {
		method: "POST",
		headers,
		body: body === undefined ? undefined : JSON.stringify(body),
		signal: init?.signal
	});
	if (!response.ok) throw await toResponseError(response);
	return (await response.json()) as T;
};

// ---- shared types, mirrored from tranquil-pds's delegation api ----

export type DelegationScope = string;

export interface ScopePreset {
	name: string;
	label: string;
	description: string;
	scopes: DelegationScope;
}

export interface ControllerInfo {
	did: Did;
	handle?: Handle;
	grantedScopes: DelegationScope;
	grantedAt: string;
	isActive: boolean;
	isLocal: boolean;
}

export type DelegationActionType =
	| "GrantCreated"
	| "GrantRevoked"
	| "ScopesModified"
	| "TokenIssued"
	| "RepoWrite"
	| "BlobUpload"
	| "AccountAction";

export interface AuditLogEntry {
	id: string;
	delegatedDid: Did;
	actorDid: Did;
	controllerDid?: Did;
	actionType: DelegationActionType;
	actionDetails?: unknown;
	createdAt: string;
}

export interface ResolvedIdentity {
	did: Did;
	handle?: Handle;
	pdsUrl?: string;
	isLocal: boolean;
}

// ---- controllers on *this* account ----

export const listControllers = (
	agent: OAuthUserAgent,
	init?: XrpcRequestInit
): Promise<ControllerInfo[]> =>
	tranquilGet<{ controllers: ControllerInfo[] }>(
		agent,
		"_delegation.listControllers",
		undefined,
		init
	).then((r) => r.controllers);

export const addController = (
	agent: OAuthUserAgent,
	input: { controllerDid: Did; grantedScopes: DelegationScope },
	init?: XrpcRequestInit
): Promise<{ success: boolean }> =>
	tranquilPost(
		agent,
		"_delegation.addController",
		{ controller_did: input.controllerDid, granted_scopes: input.grantedScopes },
		init
	);

export const removeController = (
	agent: OAuthUserAgent,
	controllerDid: Did,
	init?: XrpcRequestInit
): Promise<{ success: boolean }> =>
	tranquilPost(agent, "_delegation.removeController", { controller_did: controllerDid }, init);

export const updateControllerScopes = (
	agent: OAuthUserAgent,
	input: { controllerDid: Did; grantedScopes: DelegationScope },
	init?: XrpcRequestInit
): Promise<{ success: boolean }> =>
	tranquilPost(
		agent,
		"_delegation.updateControllerScopes",
		{ controller_did: input.controllerDid, granted_scopes: input.grantedScopes },
		init
	);

// ---- accounts this account controls ----

export const listControlledAccounts = (
	agent: OAuthUserAgent,
	init?: XrpcRequestInit
): Promise<DelegatedAccountInfo[]> =>
	tranquilGet<{ accounts: DelegatedAccountInfo[] }>(
		agent,
		LIST_DELEGATES_ENDPOINT,
		undefined,
		init
	).then((r) => r.accounts);

export const createDelegatedAccount = (
	agent: OAuthUserAgent,
	input: CreateDelegatedAccountInput,
	init?: XrpcRequestInit
): Promise<CreateDelegatedAccountOutput> =>
	tranquilPost(agent, CREATE_DELEGATE_ENDPOINT, input, init);

// ---- audit log, scope presets, identity resolution ----

export const getAuditLog = (
	agent: OAuthUserAgent,
	params?: { limit?: number; offset?: number },
	init?: XrpcRequestInit
): Promise<{ entries: AuditLogEntry[]; total: number }> =>
	tranquilGet(agent, "_delegation.getAuditLog", params as Record<string, QueryValue>, init);

export const getScopePresets = (
	agent: OAuthUserAgent,
	init?: XrpcRequestInit
): Promise<ScopePreset[]> =>
	tranquilGet<{ presets: ScopePreset[] }>(
		agent,
		"_delegation.getScopePresets",
		undefined,
		init
	).then((r) => r.presets);

export const resolveController = (
	agent: OAuthUserAgent,
	identifier: string,
	init?: XrpcRequestInit
): Promise<ResolvedIdentity> =>
	tranquilGet(agent, "_delegation.resolveController", { identifier }, init);
