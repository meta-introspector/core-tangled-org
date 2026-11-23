import { afterEach, expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { attest, attestToPocketAt, pendingAttestations } from "#lib/api/attestation.ts";
import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
import { declarationsIn, nameTaken } from "#lib/api/declaration.ts";
import { atUriOf, cidOf, datetimeOf, didOf, recordKeyOf } from "#lib/api/syntax.ts";
import { loginScopeFor } from "#lib/oauth-client-metadata.ts";
import type { Fetch } from "#lib/fetch.ts";

vi.mock("$app/env", () => ({ browser: true }));
vi.mock("#lib/auth.svelte.ts", () => ({ getBrowserAuth: () => ({ pocketServiceDid }) }));

const bobbinUrl = "https://bobbin.test";
const pdsUrl = "https://pds.test";
const pocketServiceDid = didOf("did:web:app.test");
const owner = didOf("did:plc:owner");
const repo = didOf("did:plc:hiddenrepo");
const rkey = recordKeyOf("hidden-name");

const mockSession = (method: string) => {
	const lxm = `com.bad-example.pocket.${method}`;
	const pds = vi.fn<Fetch>(async (input) => {
		const url = String(input);
		if (url.includes("getServiceAuth")) return Response.json({ token: "jwt" });
		if (url.includes("getRecord"))
			return Response.json({ error: "RecordNotFound" }, { status: 404 });
		return new Response(null, { status: 200 });
	});
	const agent = {
		sub: owner,
		handle: (path: string, init: RequestInit) => pds(new URL(path, pdsUrl), init),
		session: {
			token: { scope: loginScopeFor({ pocket: pocketServiceDid }) }
		}
	} as unknown as OAuthUserAgent;
	const bobbin = vi.fn<Fetch>(async (input) =>
		String(input).endsWith(`/${lxm}`)
			? new Response(null, { status: 200 })
			: Response.json({ error: "RecordNotFound" }, { status: 404 })
	);
	vi.stubGlobal("fetch", bobbin);
	const expectDirect = () => {
		const pdsRequests = pds.mock.calls.map(([input]) => new URL(String(input)));
		expect(pdsRequests.map((url) => url.pathname)).not.toContain(`/xrpc/${lxm}`);
		const mint = pdsRequests.find(
			(url) => url.pathname === "/xrpc/com.atproto.server.getServiceAuth"
		);
		expect(mint?.searchParams.get("aud")).toBe(`${pocketServiceDid}#tangled_pocket`);
		expect(mint?.searchParams.get("lxm")).toBe(lxm);
		const calls = bobbin.mock.calls.filter(([input]) => String(input).includes(`/xrpc/${lxm}`));
		expect(calls).toHaveLength(1);
		const [[input, init]] = calls;
		const url = new URL(String(input));
		expect(url.origin).toBe(bobbinUrl);
		expect(url.pathname).toBe(`/xrpc/${lxm}`);
		expect(new Headers(init?.headers).get("authorization")).toBe("Bearer jwt");
		return { input, init };
	};
	return { agent, bobbin, pds, expectDirect };
};

afterEach(() => vi.unstubAllGlobals());

it("does not send a private declaration through a pinned session's PDS", async () => {
	const { agent, expectDirect } = mockSession("putRecord");
	await declarationsIn(agent, bobbinUrl, true).add(rkey, {
		$type: "org.tangled.repo.declaration",
		repo,
		createdAt: datetimeOf("2026-11-01T00:00:00.000Z")
	});
	const { init } = expectDirect();
	expect(JSON.parse(String(init?.body))).toMatchObject({ rkey, record: { repo } });
});

it("does not check pocket for a taken repo name through a pinned session's PDS", async () => {
	const { agent, bobbin, pds, expectDirect } = mockSession("getRecord");
	const ctx = createAuthenticatedBobbinClient({ bobbinUrl, pocketServiceDid }, agent);
	await expect(nameTaken(agent, ctx, rkey, true)).resolves.toBe(false);
	const { input } = expectDirect();
	expect(new URL(String(input)).searchParams.get("rkey")).toBe(rkey);
	expect(pds.mock.calls.map(([url]) => new URL(String(url)).pathname)).toEqual([
		"/xrpc/com.atproto.server.getServiceAuth"
	]);
	const [[lookup, request]] = bobbin.mock.calls;
	expect(String(lookup)).toBe(
		`${bobbinUrl}/xrpc/org.tangled.temp.repo.getRepoByName?owner=did%3Aplc%3Aowner&name=${rkey}`
	);
	expect(new Headers(request?.headers).has("authorization")).toBe(false);
});

it("does not send a private attestation through a pinned session's PDS", async () => {
	const { agent, expectDirect } = mockSession("putRecord");
	const subject = {
		uri: atUriOf(`at://${repo}/org.tangled.track.ticket/3labc`),
		cid: cidOf("bafyreimister" + "a".repeat(46))
	};
	vi.stubGlobal("localStorage", new MapStorage());
	attestToPocketAt(bobbinUrl);
	attest(agent, subject, undefined, undefined, true);
	await vi.waitFor(() => expect(pendingAttestations(owner)).toEqual([]));
	const { init } = expectDirect();
	expect(JSON.parse(String(init?.body))).toMatchObject({ record: { subject } });
});

class MapStorage {
	private values = new Map<string, string>();
	get length() {
		return this.values.size;
	}
	key(index: number) {
		return [...this.values.keys()][index] ?? null;
	}
	getItem(key: string) {
		return this.values.get(key) ?? null;
	}
	setItem(key: string, value: string) {
		this.values.set(key, value);
	}
	removeItem(key: string) {
		this.values.delete(key);
	}
}
