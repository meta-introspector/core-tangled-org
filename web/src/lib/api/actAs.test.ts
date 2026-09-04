import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent, Session } from "@atcute/oauth-browser-client";
import { describe, expect, it, vi } from "vitest";
import {
	createDelegatedSession,
	delegatedSessionController,
	type DelegatedSessionDependencies
} from "$lib/api/actAs";

const sessionWithClaims = (claims: unknown): Session => {
	const payload = btoa(JSON.stringify(claims))
		.replace(/=/g, "")
		.replace(/\+/g, "-")
		.replace(/\//g, "_");
	return { token: { access: `header.${payload}.signature` } } as Session;
};

describe("delegatedSessionController", () => {
	it("returns the controller DID from the access token act claim", () => {
		const controller = "did:plc:controller" as Did;
		expect(delegatedSessionController(sessionWithClaims({ act: { sub: controller } }))).toBe(
			controller
		);
	});

	it("rejects sessions without a valid controller claim", () => {
		expect(delegatedSessionController(sessionWithClaims({ sub: "did:plc:org" }))).toBeNull();
		expect(delegatedSessionController({ token: { access: "opaque" } } as Session)).toBeNull();
	});
});

describe("createDelegatedSession", () => {
	it("performs the delegated OAuth handshake through injected dependencies", async () => {
		const delegatedDid = "did:plc:org" as Did;
		const requestUri = "urn:ietf:params:oauth:request_uri:request-1";
		const handle = vi.fn(async () => Response.json({ success: true }, { status: 200 }));
		const controllerAgent = {
			session: {
				info: { aud: "https://pds.example" },
				token: { scope: "atproto repo:sh.tangled.repo" }
			},
			handle
		} as unknown as OAuthUserAgent;
		const session = {
			info: { sub: delegatedDid, aud: "https://pds.example" },
			token: { access: "access", scope: "atproto" },
			dpopKey: {}
		} as Session;
		const delegatedAgent = { session } as OAuthUserAgent;
		const createAuthorization = vi.fn(async () => {
			const url = new URL("https://pds.example/oauth/authorize");
			url.searchParams.set("request_uri", requestUri);
			return url;
		});
		const fetchFn = vi
			.fn<typeof globalThis.fetch>()
			.mockResolvedValueOnce(
				Response.json({
					scopes: [
						{ scope: "atproto" },
						{ scope: "repo:allowed" },
						{ scope: "repo:restricted", restricted: true }
					],
					permission_sets: [{ include_scope: "include:example.permissions" }]
				})
			)
			.mockResolvedValueOnce(
				Response.json({
					redirect_uri:
						"https://pds.example/oauth/authorize/redirect?code=code-1&state=state-1"
				})
			);
		const finalize = vi.fn(async (_params: URLSearchParams) => ({ session, state: null }));
		const createAgent = vi.fn(() => delegatedAgent);
		const dependencies = {
			createAuthorizationUrl: createAuthorization,
			finalizeAuthorization: finalize,
			fetch: fetchFn,
			createAgent
		} as unknown as DelegatedSessionDependencies;

		const agent = await createDelegatedSession(controllerAgent, delegatedDid, dependencies);

		expect(agent).toBe(delegatedAgent);
		expect(createAgent).toHaveBeenCalledWith(session);
		expect(handle).toHaveBeenCalledWith("/oauth/delegation/auth-token", {
			method: "POST",
			headers: { "content-type": "application/json" },
			body: JSON.stringify({ request_uri: requestUri, delegated_did: delegatedDid })
		});
		expect(fetchFn).toHaveBeenCalledTimes(2);
		const approval = fetchFn.mock.calls[1][1] as RequestInit;
		expect(JSON.parse(String(approval.body))).toEqual({
			request_uri: requestUri,
			approved_scopes: ["atproto", "repo:allowed", "include:example.permissions"],
			remember: false
		});
		expect(finalize).toHaveBeenCalledTimes(1);
		const params = finalize.mock.calls[0][0];
		expect(Object.fromEntries(params)).toEqual({
			iss: "https://pds.example",
			code: "code-1",
			state: "state-1"
		});
	});
});
