import { PlcDidDocumentResolver } from "@atcute/identity-resolver";
import type { Did } from "@atcute/lexicons/syntax";
import type { ConfigureOAuthOptions, Session } from "@atcute/oauth-browser-client";
import {
	TokenRefreshError,
	deleteStoredSessionAt,
	finalizeAuthorization,
	getSession,
	whileNoStoredSession
} from "@atcute/oauth-browser-client";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createAuth, knotOfRepoDid, type Auth } from "#lib/auth.svelte.ts";
import { hasPinnedRpc } from "#lib/auth/scopes.ts";
import { MANAGE_ACCOUNT_SCOPE } from "#lib/oauth-client-metadata.ts";

const oauth = vi.hoisted(() => ({ options: undefined as ConfigureOAuthOptions | undefined }));

vi.mock("@atcute/oauth-browser-client", async (importOriginal) => {
	const mod = await importOriginal<Record<string, unknown>>();
	class MockOAuthUserAgent {
		readonly sub: string;
		getSession = vi.fn(async () => this.session);
		signOut = vi.fn(async () => {});
		constructor(readonly session: { info: { sub: string } }) {
			this.sub = session.info.sub;
		}
	}
	return {
		...mod,
		OAuthUserAgent: MockOAuthUserAgent,
		configureOAuth: (options: ConfigureOAuthOptions) => (oauth.options = options),
		finalizeAuthorization: vi.fn(),
		getSession: vi.fn(),
		listStoredSessions: vi.fn(() => []),
		deleteStoredSession: vi.fn(),
		deleteStoredSessionAt: vi.fn(async () => true),
		// another tab's session for the account is stored, unless a test says otherwise
		whileNoStoredSession: vi.fn(async () => false)
	};
});

const mockedFinalize = vi.mocked(finalizeAuthorization);
const mockedGetSession = vi.mocked(getSession);

const alice = "did:plc:alice" as Did;
const bob = "did:plc:bob" as Did;
const liveSession = (did: Did): Session => ({ info: { sub: did } }) as unknown as Session;
const response = { code: "c", state: "sid", iss: "https://pds.example" };

const watch = (read: () => unknown) => {
	let runs = 0;
	const stop = $effect.root(() => {
		$effect(() => {
			read();
			runs++;
		});
	});
	flushSync();
	return {
		get runs() {
			flushSync();
			return runs;
		},
		stop
	};
};

const settle = (auth: Auth) => vi.waitFor(() => expect(auth.state.kind).toBe("authenticated"));

beforeEach(() => {
	vi.clearAllMocks();
	localStorage.clear();
	vi.stubGlobal(
		"fetch",
		vi.fn(async (input: URL) => {
			const did = new URL(input).searchParams.get("identifier");
			return Response.json({ did, handle: `${did?.slice(8)}.example` });
		})
	);
});

afterEach(() => {
	vi.unstubAllGlobals();
});

it("registers the configured Pocket audience in the loopback client ID", async () => {
	const pocketServiceDid = "did:web:pocket.dev.test%3A4443";
	const auth = createAuth("http://bobbin.example", null, { pocketServiceDid });
	await auth.refresh();

	const clientId = new URL(oauth.options!.metadata.client_id);
	expect(
		hasPinnedRpc(
			auth.oauthScope,
			"com.bad-example.pocket.putPreferences",
			`${pocketServiceDid}#tangled_pocket`
		)
	).toBe(true);
	expect(clientId.searchParams.get("scope")).toBe(`${auth.oauthScope} ${MANAGE_ACCOUNT_SCOPE}`);
});

it("takes the knot host from a repository DID service endpoint with a repo path", async () => {
	const did = "did:plc:repopublication";
	const resolve = vi.spyOn(PlcDidDocumentResolver.prototype, "resolve").mockResolvedValue({
		id: did,
		service: [
			{
				id: "#atproto_pds",
				type: "AtprotoPersonalDataServer",
				serviceEndpoint: "https://a-different-host.test"
			},
			{
				id: "#tangled_knot",
				type: "TangledKnot",
				serviceEndpoint: "https://knot.test:8443/repo/wn7c4d77uippqbvmqnaxkkqqru"
			}
		]
	});
	try {
		await expect(knotOfRepoDid(did)).resolves.toBe("knot.test:8443");
	} finally {
		resolve.mockRestore();
	}
});

describe("auth readers", () => {
	it("don't rerun while the same account finishes signing in", async () => {
		mockedFinalize.mockResolvedValue({ session: liveSession(alice), state: null });
		const auth = createAuth("http://bobbin.example", { did: alice, handle: "alice.example" });
		const did = watch(() => auth.currentDid);
		const agent = watch(() => auth.agent);

		await auth.completePendingSignIn("#state=sid&code=c");
		await settle(auth);

		expect(did.runs).toBe(1);
		// once with no agent yet, once when it arrives
		expect(agent.runs).toBe(2);
		did.stop();
		agent.stop();
	});

	it("rerun when the account changes or signs out", async () => {
		mockedFinalize.mockResolvedValueOnce({ session: liveSession(alice), state: null });
		const auth = createAuth("http://bobbin.example", null);
		await auth.completeAuthorization(alice, response);
		await settle(auth);
		const did = watch(() => auth.currentDid);

		mockedFinalize.mockResolvedValueOnce({ session: liveSession(bob), state: null });
		await auth.completeAuthorization(bob, response);
		await settle(auth);
		expect(auth.currentDid).toBe(bob);
		expect(did.runs).toBe(2);

		await auth.signOut();
		expect(auth.currentDid).toBeNull();
		expect(did.runs).toBe(3);
		did.stop();
	});

	it("don't rerun an effect that asked agentFor for an agent", async () => {
		mockedGetSession.mockResolvedValue(liveSession(alice));
		const auth = createAuth("http://bobbin.example", null);
		let pending: Promise<unknown> = Promise.resolve();
		const effect = watch(() => {
			pending = auth.agentFor(alice, { relogin: false });
		});
		await pending;

		mockedFinalize.mockResolvedValue({ session: liveSession(bob), state: null });
		await auth.completeAuthorization(bob, response);
		await settle(auth);

		expect(effect.runs).toBe(1);
		effect.stop();
	});
});

describe("oauth setup", () => {
	it("logs a session that could not be stored", async () => {
		await createAuth("http://bobbin.example", null).refresh();
		const error = vi.spyOn(console, "error").mockImplementation(() => {});
		const cause = new DOMException("full", "QuotaExceededError");

		oauth.options?.onPersistError?.(alice, cause);

		expect(error).toHaveBeenCalledWith(expect.stringContaining(alice), cause);
		error.mockRestore();
	});

	it("stays a public client unless the server signs assertions", async () => {
		await createAuth("http://bobbin.example", null).refresh();
		expect(oauth.options?.fetchClientAssertion).toBeUndefined();
	});
});

describe("a tab whose stored session is gone", () => {
	const seed = { did: alice, handle: "alice.example" };

	it("signs out here and leaves a current account another tab has stored since", async () => {
		localStorage.setItem("tangled.currentDid", alice);
		mockedGetSession.mockRejectedValue(new TokenRefreshError(alice, "session deleted"));
		const auth = createAuth("http://bobbin.example", seed);

		await auth.refresh();

		expect(auth.state.kind).toBe("logged-out");
		expect(localStorage.getItem("tangled.currentDid")).toBe(alice);
		expect(deleteStoredSessionAt).not.toHaveBeenCalled();
	});

	it("clears a current account that nothing is stored behind", async () => {
		localStorage.setItem("tangled.currentDid", alice);
		mockedGetSession.mockRejectedValue(new TokenRefreshError(alice, "session deleted"));
		vi.mocked(whileNoStoredSession).mockImplementationOnce(async (_did, run) => {
			run();
			return true;
		});
		const auth = createAuth("http://bobbin.example", seed);

		await auth.refresh();

		expect(whileNoStoredSession).toHaveBeenCalledWith(alice, expect.any(Function));
		expect(localStorage.getItem("tangled.currentDid")).toBeNull();
		expect(deleteStoredSessionAt).not.toHaveBeenCalled();
	});

	it("signs out here when the library finds the session gone under it", async () => {
		mockedGetSession.mockResolvedValue(liveSession(alice));
		const auth = createAuth("http://bobbin.example", seed);
		await auth.refresh();
		await settle(auth);
		localStorage.setItem("tangled.currentDid", alice);

		oauth.options!.onSessionGone!(alice);

		expect(auth.state.kind).toBe("logged-out");
		expect(localStorage.getItem("tangled.currentDid")).toBe(alice);
	});

	it("names the signed in account only once its session is stored", async () => {
		let namedWhileStoring: string | null = "unset";
		mockedFinalize.mockImplementationOnce(async () => {
			namedWhileStoring = localStorage.getItem("tangled.currentDid");
			return { session: liveSession(alice), state: null };
		});
		const auth = createAuth("http://bobbin.example", seed);

		await auth.completePendingSignIn("#state=sid&code=c&iss=https://pds.example");

		expect(namedWhileStoring).toBeNull();
		expect(localStorage.getItem("tangled.currentDid")).toBe(alice);
	});

	it("clears the current account for every tab once it forgot the refused session", async () => {
		localStorage.setItem("tangled.currentDid", alice);
		mockedGetSession.mockRejectedValue(
			new TokenRefreshError(alice, "session was revoked", { revision: 3 })
		);
		const auth = createAuth("http://bobbin.example", seed);

		await auth.refresh();

		expect(deleteStoredSessionAt).toHaveBeenCalledWith(alice, 3);
		expect(localStorage.getItem("tangled.currentDid")).toBeNull();
	});

	it("keeps the current account when another tab replaced the refused session", async () => {
		localStorage.setItem("tangled.currentDid", alice);
		mockedGetSession.mockRejectedValue(
			new TokenRefreshError(alice, "session was revoked", { revision: 3 })
		);
		vi.mocked(deleteStoredSessionAt).mockResolvedValueOnce(false);
		const auth = createAuth("http://bobbin.example", seed);

		await auth.refresh();

		expect(localStorage.getItem("tangled.currentDid")).toBe(alice);
	});
});
