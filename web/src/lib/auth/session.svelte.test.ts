import {
	configureOAuth,
	getSession,
	listStoredSessions,
	whileNoStoredSession,
	type Session
} from "@atcute/oauth-browser-client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { forgetRefusedSession } from "#lib/auth/session.ts";

const sub = "did:plc:tabs";
const store = "test.oauth.forget";
const record = `${store}:sessions:${sub}`;
const tokenUrl = "https://pds.example/oauth/token";

const sessionWith = async (refresh: string): Promise<Session> => {
	const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, [
		"sign",
		"verify"
	]);
	const jwk = await crypto.subtle.exportKey("jwk", pair.privateKey);
	return {
		info: {
			sub,
			aud: "https://pds.example",
			server: {
				issuer: "https://pds.example",
				authorization_endpoint: "https://pds.example/oauth/authorize",
				token_endpoint: tokenUrl
			}
		},
		dpopKey: { ...jwk, alg: "ES256" },
		// expired, so getSession has to refresh
		token: { type: "DPoP", scope: "atproto", access: "old", refresh, expires_at: 0 }
	} as Session;
};

// what another tab's write looks like from here
const storeFromElsewhere = (session: Session, revision: number) =>
	localStorage.setItem(record, JSON.stringify({ value: session, revision, expiresAt: null }));

const stored = () => JSON.parse(localStorage.getItem(record) ?? "null")?.value as Session | null;

const refusedWith = (error: string) =>
	vi.stubGlobal(
		"fetch",
		vi.fn(async () => Response.json({ error }, { status: 400 }))
	);

const refusal = () =>
	getSession(sub).then(
		() => expect.unreachable("the refresh should have been refused"),
		(cause: unknown) => cause
	);

beforeEach(() => {
	configureOAuth({
		storageName: store,
		metadata: {
			client_id: "https://client.example/meta",
			redirect_uri: "https://client.example/callback"
		},
		identityResolver: {
			resolve: async () => {
				throw new Error("unused");
			}
		}
	});
});

afterEach(() => {
	vi.unstubAllGlobals();
	for (const key of Object.keys(localStorage))
		if (key.startsWith(store + ":")) localStorage.removeItem(key);
});

it.each(["invalid_grant", "invalid_token"])(
	"forgets the session the pds refused with %s",
	async (error) => {
		storeFromElsewhere(await sessionWith("spent"), 1);
		refusedWith(error);

		expect(await forgetRefusedSession(sub, await refusal())).toBe(true);
		expect(listStoredSessions()).not.toContain(sub);
	}
);

it("keeps a session another tab stored after the refused one", async () => {
	storeFromElsewhere(await sessionWith("spent"), 1);
	refusedWith("invalid_grant");
	const cause = await refusal();

	storeFromElsewhere(await sessionWith("fresh"), 2);

	expect(await forgetRefusedSession(sub, cause)).toBe(false);
	expect(stored()?.token.refresh).toBe("fresh");
});

it("forgets nothing for a session that was never stored, not even one stored right after", async () => {
	const cause = await refusal();

	storeFromElsewhere(await sessionWith("fresh"), 1);

	expect(await forgetRefusedSession(sub, cause)).toBe(false);
	expect(stored()?.token.refresh).toBe("fresh");
});

it("waits for a session stored under the lock before calling the account stale", async () => {
	const storing = Promise.withResolvers<void>();
	const exchange = navigator.locks.request(`atcute-oauth:${sub}`, () => storing.promise);
	const stale = vi.fn();
	const checked = whileNoStoredSession(sub, stale);

	storeFromElsewhere(await sessionWith("fresh"), 1);
	storing.resolve();
	await exchange;

	expect(await checked).toBe(false);
	expect(stale).not.toHaveBeenCalled();
});

it("calls an account nothing is stored behind stale", async () => {
	const stale = vi.fn();

	expect(await whileNoStoredSession(sub, stale)).toBe(true);
	expect(stale).toHaveBeenCalledOnce();
});
