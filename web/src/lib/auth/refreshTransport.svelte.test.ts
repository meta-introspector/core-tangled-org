import { configureOAuth, OAuthUserAgent, type Session } from "@atcute/oauth-browser-client";
import { fromBase64Url, toBase64Url } from "#lib/base64url.ts";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
	readReceipt,
	saveReceipt,
	dropReceipt,
	REFRESH_MESSAGE,
	type RefreshMessage
} from "#lib/auth/refreshJournal.ts";
import { refreshTransport } from "#lib/auth/refreshTransport.ts";
import { handleRefresh } from "#lib/auth/refreshWorker.ts";

const sub = "did:plc:test";
const url = "https://pds.example/oauth/token";
const token = { type: "DPoP", scope: "atproto", access: "old", refresh: "original" };
const form = "grant_type=refresh_token&refresh_token=original&client_assertion=jwt";
const proof = "signed-proof";
const fresh = {
	sub,
	scope: "atproto",
	token_type: "DPoP",
	access_token: "fresh",
	refresh_token: "rotated",
	expires_in: 3600
};
const send = (t = token) =>
	refreshTransport.fetchRefresh(
		new Request(url, {
			method: "POST",
			headers: { dpop: proof, "content-type": "application/x-www-form-urlencoded" },
			body: form
		}),
		sub,
		t
	);
const getter = (get: () => unknown) =>
	Object.defineProperty(navigator, "serviceWorker", { configurable: true, get });
const use = (postMessage: (message: RefreshMessage, ports: MessagePort[]) => void) =>
	getter(() => ({ controller: { postMessage } }));
const waits: Promise<void>[] = [];
const dispatch = (data: RefreshMessage, ports: MessagePort[]) =>
	handleRefresh({ origin: location.origin, data, ports, waitUntil: (p) => waits.push(p) });
const network = vi.fn(async (_input: RequestInfo | URL, _init?: RequestInit) =>
	Response.json(fresh, { headers: { "dpop-nonce": "n" } })
);
beforeEach(() => {
	network.mockClear();
	vi.stubGlobal("fetch", network);
});
afterEach(async () => {
	Reflect.deleteProperty(navigator, "serviceWorker");
	vi.useRealTimers();
	vi.unstubAllGlobals();
	await Promise.all(waits.splice(0));
	await dropReceipt(sub);
});

it("lets atcute consume the exact signed POST; only a durable session write releases the receipt", async () => {
	use(dispatch);
	const result = await send();
	expect(network).toHaveBeenCalledOnce();
	expect(network.mock.calls[0]).toEqual([
		url,
		expect.objectContaining({
			method: "POST",
			body: form,
			headers: { dpop: proof, "content-type": "application/x-www-form-urlencoded" }
		})
	]);
	expect(result.headers.get("dpop-nonce")).toBe("n");
	expect(await result.json()).toEqual(fresh);
	const receipt = await readReceipt(sub);
	expect(receipt?.response?.body).toBe(JSON.stringify(fresh));
	expect(JSON.stringify(receipt)).not.toContain(token.refresh);
	refreshTransport.onSessionSaved(sub);
	await vi.waitFor(async () => expect(await readReceipt(sub)).toBeUndefined());
});

it("keeps the POST and IDB commit in waitUntil after the port disconnects; an uncontrolled page recovers it", async () => {
	const { port1, port2 } = new MessageChannel();
	let lifetime: Promise<void> | undefined;
	const fingerprint = await crypto.subtle.digest(
		"SHA-256",
		new TextEncoder().encode(JSON.stringify([url, token.access, token.refresh]))
	);
	const key = toBase64Url(fingerprint);
	port1.onmessage = () => {
		port1.postMessage({ url, body: form, proof });
		port1.close();
	};
	handleRefresh({
		origin: location.origin,
		data: { type: REFRESH_MESSAGE, sub, ticket: "ticket", fingerprint: key },
		ports: [port2],
		waitUntil: (p) => {
			lifetime = p;
		}
	});
	expect(lifetime).toBeInstanceOf(Promise);
	await lifetime;
	const receipt = (await readReceipt(sub))!;
	receipt.response!.received -= 60_000;
	await saveReceipt(sub, receipt);
	getter(() => ({ controller: null }));
	expect(await (await send()).json()).toEqual({ ...fresh, expires_in: 3540 });
	expect(network).toHaveBeenCalledOnce();
	await send({ ...token, access: "re-authorized" });
	expect(network).toHaveBeenCalledTimes(2);
});

it.each([
	[
		"private browsing",
		() => {
			throw new DOMException("blocked", "SecurityError");
		}
	],
	["not controlling", () => ({ controller: null })],
	[
		"postMessage throws",
		() => ({
			controller: {
				postMessage() {
					throw new Error("dead");
				}
			}
		})
	],
	[
		"worker rejects message",
		() => ({
			controller: {
				postMessage(_m: unknown, [port]: MessagePort[]) {
					port.postMessage({});
				}
			}
		})
	]
] as const)("falls back to the direct request: %s", async (_name, get) => {
	getter(get);
	expect(await (await send()).json()).toEqual(fresh);
	expect(network.mock.calls).toEqual([[expect.any(Request)]]);
});

it("does not authorize a worker that wakes after fallback", async () => {
	vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
	const message = Promise.withResolvers<[RefreshMessage, MessagePort[]]>();
	use((m, p) => message.resolve([m, p]));
	const result = send();
	const [m, p] = await message.promise;
	await vi.advanceTimersByTimeAsync(2001);
	expect(await (await result).json()).toEqual(fresh);
	vi.useRealTimers();
	const newer = { ticket: "new", fingerprint: "new" };
	await saveReceipt(sub, newer);
	dispatch(m, p);
	await waits.at(-1);
	expect(await readReceipt(sub)).toEqual(newer);
	expect(network).toHaveBeenCalledOnce();
});

it("doesn't send a second POST when the worker reports a post-send network error", async () => {
	use(dispatch);
	network.mockRejectedValueOnce(new TypeError("network error"));
	await expect(send()).rejects.toThrow("Failed to fetch");
	expect(network).toHaveBeenCalledOnce();
});

it("a reply lost after authorization joins the worker lock instead of racing its POST", async () => {
	vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
	const started = Promise.withResolvers<void>();
	const finish = Promise.withResolvers<Response>();
	network.mockImplementationOnce(() => {
		started.resolve();
		return finish.promise;
	});
	use(dispatch);
	const result = send();
	await started.promise;
	await vi.advanceTimersByTimeAsync(35_001);
	expect(network).toHaveBeenCalledOnce();
	finish.resolve(Response.json(fresh));
	expect(await (await result).json()).toEqual(fresh);
	expect(network).toHaveBeenCalledOnce();
});

it("reuses a saved response through the worker across content-type case and clears it on save or delete", async () => {
	use(dispatch);
	network.mockResolvedValueOnce(
		new Response(JSON.stringify(fresh), {
			status: 200,
			headers: { "content-type": "Application/JSON; charset=utf-8" }
		})
	);
	expect(await (await send()).json()).toEqual(fresh);
	const firstTicket = (await readReceipt(sub))?.ticket;
	expect(firstTicket).toBeDefined();

	expect(await (await send()).json()).toEqual(fresh);
	expect(network).toHaveBeenCalledOnce();
	expect((await readReceipt(sub))?.ticket).not.toBe(firstTicket);

	refreshTransport.onSessionSaved(sub);
	await vi.waitFor(async () => expect(await readReceipt(sub)).toBeUndefined());

	await saveReceipt(sub, { ticket: "orphan", fingerprint: "old" });
	refreshTransport.onSessionDeleted(sub);
	await vi.waitFor(async () => expect(await readReceipt(sub)).toBeUndefined());
});

it("falls back before dispatch if the refresh journal is blocked", async () => {
	use(dispatch);
	vi.stubGlobal("indexedDB", {
		open() {
			throw new DOMException("blocked", "SecurityError");
		}
	});
	expect(await (await send()).json()).toEqual(fresh);
	expect(network.mock.calls).toEqual([[expect.any(Request)]]);
});

it("atcute converges two early 401s on one rotation, including a DPoP nonce challenge", async () => {
	use(dispatch);
	const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, [
		"sign",
		"verify"
	]);
	const jwk = await crypto.subtle.exportKey("jwk", pair.privateKey);
	const session = {
		info: {
			sub,
			aud: "https://resource.example",
			server: {
				issuer: "https://pds.example",
				authorization_endpoint: "https://pds.example/oauth/authorize",
				token_endpoint: url
			}
		},
		dpopKey: { ...jwk, alg: "ES256" },
		token: { ...token, expires_at: Date.now() + 3600_000 }
	} as Session;
	const store = "test.oauth.refresh";
	const record = `${store}:sessions:${sub}`;
	localStorage.setItem(record, JSON.stringify({ value: session, revision: 1, expiresAt: null }));
	configureOAuth({
		...refreshTransport,
		storageName: store,
		metadata: {
			client_id: "https://client.example/meta",
			redirect_uri: "https://client.example/callback"
		},
		identityResolver: {
			resolve: async () => {
				throw new Error("unused");
			}
		},
		fetchClientAssertion: async () => ({
			client_assertion: "jwt",
			client_assertion_type: "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
		})
	});
	const proofs: string[] = [];
	network.mockImplementation(async (input, init) => {
		const req = new Request(input, init);
		if (req.url !== url)
			return req.headers.get("authorization") === "DPoP fresh"
				? new Response("ok")
				: new Response(null, {
						status: 401,
						headers: { "www-authenticate": 'DPoP error="invalid_token"' }
					});
		proofs.push(req.headers.get("dpop")!);
		expect(new URLSearchParams(await req.text()).get("client_assertion")).toBe("jwt");
		return proofs.length === 1
			? Response.json(
					{ error: "use_dpop_nonce" },
					{ status: 400, headers: { "dpop-nonce": "challenge" } }
				)
			: Response.json(fresh);
	});
	try {
		const agents = [new OAuthUserAgent(session), new OAuthUserAgent(session)];
		const responses = await Promise.all(agents.map((agent) => agent.handle("/resource")));
		expect(responses.map((r) => r.status)).toEqual([200, 200]);
		expect(proofs).toHaveLength(2);
		const payload = JSON.parse(
			new TextDecoder().decode(fromBase64Url(proofs[1].split(".")[1]))
		);
		expect(payload).toMatchObject({ nonce: "challenge", htu: url });
		expect(JSON.parse(localStorage.getItem(record)!).value.token.refresh).toBe("rotated");
		await vi.waitFor(async () => expect(await readReceipt(sub)).toBeUndefined());
	} finally {
		for (const key of Object.keys(localStorage))
			if (key.startsWith(store + ":")) localStorage.removeItem(key);
	}
});
