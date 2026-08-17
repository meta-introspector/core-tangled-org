import type { Did } from "@atcute/lexicons/syntax";
import type { Session } from "@atcute/oauth-browser-client";
import {
	OAuthResponseError,
	OAuthUserAgent,
	TokenRefreshError,
	deleteStoredSession,
	getSession
} from "@atcute/oauth-browser-client";
import { type Mock, beforeEach, describe, expect, it, vi } from "vitest";
import { createAuth } from "./auth.svelte";

interface MockAgent {
	sub: string;
	getSession: Mock;
}

vi.mock("@atcute/oauth-browser-client", async (importOriginal) => {
	const mod = await importOriginal<Record<string, unknown>>();
	class MockOAuthUserAgent {
		static instances: MockOAuthUserAgent[] = [];
		readonly sub: string;
		getSession = vi.fn(async () => this.session);
		signOut = vi.fn(async () => {});
		constructor(readonly session: { info: { sub: string } }) {
			this.sub = session.info.sub;
			MockOAuthUserAgent.instances.push(this);
		}
	}
	return {
		...mod,
		OAuthUserAgent: MockOAuthUserAgent,
		configureOAuth: vi.fn(),
		createAuthorizationUrl: vi.fn(),
		finalizeAuthorization: vi.fn(),
		getSession: vi.fn(),
		listStoredSessions: vi.fn(() => []),
		deleteStoredSession: vi.fn()
	};
});

// the vi.mock above swaps in a class that records its instances
const MockedUserAgent = OAuthUserAgent as unknown as { instances: MockAgent[] };

const mockedGetSession = vi.mocked(getSession);
const mockedDeleteStoredSession = vi.mocked(deleteStoredSession);

const alice = "did:plc:alice" as Did;
const liveSession = (did: Did): Session => ({ info: { sub: did } }) as unknown as Session;

beforeEach(() => {
	vi.clearAllMocks();
	MockedUserAgent.instances.length = 0;
});

describe("agentFor", () => {
	it("returns a live agent and reuses it", async () => {
		mockedGetSession.mockResolvedValue(liveSession(alice));
		const auth = createAuth("http://127.0.0.1:1", null);

		const agent = await auth.agentFor(alice);
		expect(agent.sub).toBe(alice);
		expect(await auth.agentFor(alice)).toBe(agent);
		expect(mockedGetSession).toHaveBeenCalledTimes(1);
		expect(mockedGetSession.mock.calls[0]).toEqual([alice]);
		expect(MockedUserAgent.instances[0].getSession).toHaveBeenCalledTimes(1);
	});

	it("prunes a revoked session and throws a friendly error", async () => {
		mockedGetSession.mockRejectedValue(new TokenRefreshError(alice, "session was revoked"));
		const auth = createAuth("http://127.0.0.1:1", null);

		await expect(auth.agentFor(alice)).rejects.toThrow(/session expired/);
		expect(mockedDeleteStoredSession).toHaveBeenCalledWith(alice);
	});

	it("treats an invalid_token response from the token endpoint as dead", async () => {
		mockedGetSession.mockRejectedValue(
			new OAuthResponseError(new Response(null, { status: 400 }), {
				error: "invalid_token",
				error_description: '"exp" claim timestamp check failed'
			})
		);
		const auth = createAuth("http://127.0.0.1:1", null);

		await expect(auth.agentFor(alice)).rejects.toThrow(/session expired/);
		expect(mockedDeleteStoredSession).toHaveBeenCalledWith(alice);
	});

	it("keeps the session on transient failures", async () => {
		const cause = new TypeError("fetch failed");
		mockedGetSession.mockRejectedValue(cause);
		const auth = createAuth("http://127.0.0.1:1", null);

		await expect(auth.agentFor(alice)).rejects.toBe(cause);
		expect(mockedDeleteStoredSession).not.toHaveBeenCalled();
	});

	it("prunes a cached agent whose session died since it was minted", async () => {
		mockedGetSession.mockResolvedValue(liveSession(alice));
		const auth = createAuth("http://127.0.0.1:1", null);
		await auth.agentFor(alice);

		MockedUserAgent.instances[0].getSession.mockRejectedValue(
			new TokenRefreshError(alice, "session was revoked")
		);
		await expect(auth.agentFor(alice)).rejects.toThrow(/session expired/);
		expect(mockedDeleteStoredSession).toHaveBeenCalledWith(alice);
	});
});
