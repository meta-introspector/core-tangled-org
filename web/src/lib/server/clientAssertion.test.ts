import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { fromBase64Url, toBase64Url } from "#lib/base64url.ts";
import { fetchClientAssertion } from "#lib/auth/clientAssertion.ts";
import { jwkThumbprint, type EcPublicJwk } from "#lib/auth/jwk.ts";
import {
	ClientAssertionError,
	mintClientAssertion,
	publicJwks,
	verifyDpopProof
} from "#lib/server/clientAssertion.ts";
import type { OAuthClientKey } from "#lib/server/config.ts";
import { POST as assertionRoute } from "#routes/oauth/client-assertion/+server.ts";
import { GET as jwksRoute } from "#routes/oauth-jwks.json/+server.ts";
import { GET as metadataRoute } from "#routes/oauth-client-metadata.json/+server.ts";

const P256 = { name: "ECDSA", namedCurve: "P-256" } as const;
const ES256 = { name: "ECDSA", hash: "SHA-256" } as const;
const origin = "https://tangled.test";
const endpoint = `${origin}/oauth/client-assertion`;
const clientId = `${origin}/oauth-client-metadata.json`;
const issuer = "https://pds.example";
const enc = new TextEncoder();

const part = (value: object) => toBase64Url(enc.encode(JSON.stringify(value)));
const decode = (value: string) =>
	JSON.parse(new TextDecoder().decode(fromBase64Url(value))) as Record<string, unknown>;

const generate = () => crypto.subtle.generateKey(P256, true, ["sign", "verify"]);

const clientKey = async (kid: string): Promise<OAuthClientKey> => {
	const { kty, crv, x, y, d } = await crypto.subtle.exportKey(
		"jwk",
		(await generate()).privateKey
	);
	return { kty, crv, x, y, d, kid } as OAuthClientKey;
};

type Dpop = { keys: CryptoKeyPair; jwk: EcPublicJwk };

const dpopKey = async (): Promise<Dpop> => {
	const keys = await generate();
	const { kty, crv, x, y } = await crypto.subtle.exportKey("jwk", keys.publicKey);
	return { keys, jwk: { kty, crv, x, y } as EcPublicJwk };
};

const sign = async (privateKey: CryptoKey, header: object, payload: object) => {
	const input = `${part(header)}.${part(payload)}`;
	const signature = await crypto.subtle.sign(ES256, privateKey, enc.encode(input));
	return `${input}.${toBase64Url(signature)}`;
};

const proofFor = (
	{ keys, jwk }: Dpop,
	{ header = {}, payload = {} }: { header?: object; payload?: object } = {}
) =>
	sign(
		keys.privateKey,
		{ typ: "dpop+jwt", alg: "ES256", jwk, ...header },
		{
			htm: "POST",
			htu: endpoint,
			jti: crypto.randomUUID(),
			iat: Math.floor(Date.now() / 1000),
			...payload
		}
	);

const verifyJwt = async (jwt: string, { kty, crv, x, y }: EcPublicJwk) => {
	const [header, payload, signature] = jwt.split(".");
	const key = await crypto.subtle.importKey("jwk", { kty, crv, x, y }, P256, false, ["verify"]);
	const valid = await crypto.subtle.verify(
		ES256,
		key,
		fromBase64Url(signature),
		enc.encode(`${header}.${payload}`)
	);
	return { valid, header: decode(header), payload: decode(payload) };
};

let active: OAuthClientKey;
let previous: OAuthClientKey;
let device: Dpop;

beforeAll(async () => {
	[active, previous, device] = await Promise.all([
		clientKey("active"),
		clientKey("previous"),
		dpopKey()
	]);
});

describe("verifyDpopProof", () => {
	it("returns the thumbprint of a valid proof's key", async () => {
		const jkt = await verifyDpopProof(await proofFor(device), endpoint);
		expect(jkt).toBe(await jwkThumbprint(device.jwk));
	});

	it("ignores the query and fragment of htu", async () => {
		const proof = await proofFor(device, { payload: { htu: `${endpoint}?a=1#b` } });
		await expect(verifyDpopProof(proof, endpoint)).resolves.toBeTypeOf("string");
	});

	it.each<[string, () => Promise<string | null>, RegExp]>([
		["a missing proof", async () => null, /not a JWT/],
		["a non-jwt", async () => "nope", /not a JWT/],
		["a plain jwt", () => proofFor(device, { header: { typ: "JWT" } }), /dpop\+jwt/],
		["alg none", () => proofFor(device, { header: { alg: "none" } }), /ES256/],
		["alg HS256", () => proofFor(device, { header: { alg: "HS256" } }), /ES256/],
		["a missing key", () => proofFor(device, { header: { jwk: undefined } }), /public/],
		[
			"a private key",
			async () => {
				const { d } = await clientKey("leak");
				return proofFor(device, { header: { jwk: { ...device.jwk, d } } });
			},
			/public/
		],
		[
			"another key's signature",
			async () => proofFor({ ...(await dpopKey()), jwk: device.jwk }),
			/signature/
		],
		[
			"a tampered payload",
			async () => {
				const [header, , signature] = (await proofFor(device)).split(".");
				return `${header}.${part({ htm: "POST", htu: endpoint, jti: "x", iat: 0 })}.${signature}`;
			},
			/signature/
		],
		["htm GET", () => proofFor(device, { payload: { htm: "GET" } }), /method/],
		[
			"another path",
			() => proofFor(device, { payload: { htu: `${origin}/oauth/token` } }),
			/URL/
		],
		[
			"another origin",
			() =>
				proofFor(device, { payload: { htu: "https://evil.test/oauth/client-assertion" } }),
			/URL/
		],
		["no jti", () => proofFor(device, { payload: { jti: undefined } }), /jti/],
		[
			"a stale iat",
			() => proofFor(device, { payload: { iat: Math.floor(Date.now() / 1000) - 360 } }),
			/too old/
		],
		[
			"a future iat",
			() => proofFor(device, { payload: { iat: Math.floor(Date.now() / 1000) + 360 } }),
			/too old/
		]
	])("rejects %s", async (_, proof, reason) => {
		const rejected = verifyDpopProof(await proof(), endpoint);
		await expect(rejected).rejects.toBeInstanceOf(ClientAssertionError);
		await expect(rejected).rejects.toThrow(reason);
	});
});

describe("mintClientAssertion", () => {
	it("signs a short-lived assertion bound to the dpop key", async () => {
		const jkt = await jwkThumbprint(device.jwk);
		const now = Date.now();
		const { client_assertion, kid } = await mintClientAssertion([active, previous], {
			clientId,
			aud: issuer,
			jkt,
			now
		});

		const { valid, header, payload } = await verifyJwt(client_assertion, active);
		expect(valid).toBe(true);
		expect(kid).toBe("active");
		expect(header).toEqual({ alg: "ES256", kid: "active", typ: "JWT" });
		const iat = Math.floor(now / 1000);
		expect(payload).toEqual({
			iss: clientId,
			sub: clientId,
			aud: issuer,
			jti: expect.any(String),
			iat,
			exp: iat + 60,
			cnf: { jkt }
		});
	});

	it("keeps signing with the key a session started on", async () => {
		const jkt = await jwkThumbprint(device.jwk);
		const keys = [active, previous];
		const kept = await mintClientAssertion(keys, {
			clientId,
			aud: issuer,
			jkt,
			kid: "previous"
		});
		expect(kept.kid).toBe("previous");
		expect((await verifyJwt(kept.client_assertion, previous)).valid).toBe(true);

		const dropped = await mintClientAssertion(keys, {
			clientId,
			aud: issuer,
			jkt,
			kid: "gone"
		});
		expect(dropped.kid).toBe("active");
	});

	it("never mints for a dpop key that is one of the client keys", async () => {
		const jkt = await jwkThumbprint(previous);
		await expect(
			mintClientAssertion([active, previous], { clientId, aud: issuer, jkt })
		).rejects.toThrow(/client key/);
	});

	it.each([
		"http://pds.example",
		"https://pds.example/",
		"https://pds.example?x=1",
		"https://pds.example#x",
		"https://user:pass@pds.example",
		"pds.example",
		42,
		undefined
	])("rejects the audience %s", async (aud) => {
		await expect(mintClientAssertion([active], { clientId, aud, jkt: "jkt" })).rejects.toThrow(
			/audience/
		);
	});
});

describe("publicJwks", () => {
	it("publishes every key without its private part", () => {
		const { keys } = publicJwks([active, previous]);
		expect(keys.map((key) => key.kid)).toEqual(["active", "previous"]);
		for (const key of keys) {
			expect(key).not.toHaveProperty("d");
			expect(key).toMatchObject({ kty: "EC", crv: "P-256", use: "sig", alg: "ES256" });
		}
	});
});

const platformWith = (env: Record<string, string> = {}) => ({ env });
const configured = () =>
	platformWith({ OAUTH_CLIENT_JWKS: JSON.stringify({ keys: [active, previous] }) });

const event = (
	path: string,
	{ platform = configured(), init = {} }: { platform?: object; init?: RequestInit } = {}
) => {
	const url = new URL(path, origin);
	return { url, request: new Request(url, init), platform } as never;
};

const assertionRequest = async ({
	headers = {},
	body = { aud: issuer },
	platform
}: {
	headers?: Record<string, string>;
	body?: unknown;
	platform?: object;
} = {}) =>
	assertionRoute(
		event("/oauth/client-assertion", {
			platform,
			init: {
				method: "POST",
				headers: {
					origin,
					"sec-fetch-site": "same-origin",
					"content-type": "application/json",
					dpop: await proofFor(device),
					...headers
				},
				body: JSON.stringify(body)
			}
		})
	);

describe("POST /oauth/client-assertion", () => {
	it("is not there without keys", async () => {
		await expect(assertionRequest({ platform: platformWith() })).rejects.toMatchObject({
			status: 404
		});
	});

	it("answers a same-origin request with an uncached assertion", async () => {
		const response = await assertionRequest();
		expect(response.status).toBe(200);
		expect(response.headers.get("cache-control")).toBe("no-store");
		const { client_assertion } = (await response.json()) as { client_assertion: string };
		const { valid, payload } = await verifyJwt(client_assertion, active);
		expect(valid).toBe(true);
		expect(payload.cnf).toEqual({ jkt: await jwkThumbprint(device.jwk) });
	});

	it.each([
		["another origin", { origin: "https://evil.test" }],
		["a cross-site fetch", { "sec-fetch-site": "cross-site" }],
		["no origin", { origin: "" }]
	])("forbids %s", async (_, headers) => {
		const response = await assertionRequest({ headers });
		expect(response.status).toBe(403);
	});

	it("turns away a bad proof or audience", async () => {
		expect((await assertionRequest({ headers: { dpop: "nope" } })).status).toBe(400);
		const plain = await assertionRequest({ body: { aud: "http://pds.example" } });
		expect(plain.status).toBe(400);
		expect(await plain.json()).toMatchObject({ error: "invalid_request" });
	});
});

describe("GET /oauth-jwks.json", () => {
	it("is not there without keys", () => {
		expect(() => jwksRoute(event("/oauth-jwks.json", { platform: platformWith() }))).toThrow(
			expect.objectContaining({ status: 404 })
		);
	});

	it("serves the public keys for five minutes", async () => {
		const response = await jwksRoute(event("/oauth-jwks.json"));
		expect(response.headers.get("cache-control")).toBe("public, max-age=300");
		const body = await response.text();
		expect(body).not.toContain(active.d);
		expect(body).not.toContain(previous.d);
		expect(JSON.parse(body)).toEqual(publicJwks([active, previous]));
	});
});

describe("GET /oauth-client-metadata.json", () => {
	const metadataFor = async (platform: object) => {
		const response = await metadataRoute(event("/oauth-client-metadata.json", { platform }));
		return (await response.json()) as Record<string, unknown>;
	};

	it("stays a public client until the flag flips, even with keys", async () => {
		for (const platform of [platformWith(), configured()]) {
			const metadata = await metadataFor(platform);
			expect(metadata.token_endpoint_auth_method).toBe("none");
			expect(metadata).not.toHaveProperty("jwks_uri");
		}
	});

	it("ignores the flag without keys", async () => {
		const metadata = await metadataFor(platformWith({ OAUTH_PRIVATE_KEY_JWT: "1" }));
		expect(metadata.token_endpoint_auth_method).toBe("none");
	});

	it("asks for private_key_jwt against this origin's keys once flipped", async () => {
		const metadata = await metadataFor({
			env: { ...configured().env, OAUTH_PRIVATE_KEY_JWT: "true" }
		});
		expect(metadata).toMatchObject({
			client_id: clientId,
			token_endpoint_auth_method: "private_key_jwt",
			token_endpoint_auth_signing_alg: "ES256",
			jwks_uri: `${origin}/oauth-jwks.json`
		});
	});
});

describe("fetchClientAssertion", () => {
	const storage = new Map<string, string>();

	beforeEach(() => {
		storage.clear();
		vi.stubGlobal("location", new URL(origin));
		vi.stubGlobal("localStorage", {
			getItem: (key: string) => storage.get(key) ?? null,
			setItem: (key: string, value: string) => storage.set(key, value)
		});
	});

	afterEach(() => {
		vi.unstubAllGlobals();
	});

	const serve = (platform: object) =>
		vi.stubGlobal(
			"fetch",
			vi.fn((input: string, init: RequestInit) =>
				assertionRoute(
					event(new URL(input).pathname, {
						platform,
						init: { ...init, headers: { ...init.headers, origin } }
					})
				)
			)
		);

	const fetchFor = (dpop: Dpop) =>
		fetchClientAssertion({
			aud: issuer,
			createDpopProof: (htu, nonce) => proofFor(dpop, { payload: { htu, nonce } })
		});

	it("gets an assertion bound to the session's dpop key", async () => {
		serve(configured());
		const credentials = await fetchFor(device);

		expect(credentials.client_assertion_type).toBe(
			"urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
		);
		const { valid, payload } = await verifyJwt(credentials.client_assertion, active);
		expect(valid).toBe(true);
		expect(payload).toMatchObject({
			aud: issuer,
			cnf: { jkt: await jwkThumbprint(device.jwk) }
		});
	});

	it("keeps a session on its first key after the keys rotate", async () => {
		serve(configured());
		await fetchFor(device);

		serve(platformWith({ OAUTH_CLIENT_JWKS: JSON.stringify([previous, active]) }));
		const rotated = await fetchFor(device);
		expect((await verifyJwt(rotated.client_assertion, active)).header.kid).toBe("active");

		const fresh = await fetchFor(await dpopKey());
		expect((await verifyJwt(fresh.client_assertion, previous)).header.kid).toBe("previous");
	});

	it("fails when the server refuses", async () => {
		serve(platformWith({ OAUTH_CLIENT_JWKS: JSON.stringify([active]) }));
		await expect(
			fetchClientAssertion({
				aud: "http://pds.example",
				createDpopProof: () => proofFor(device)
			})
		).rejects.toThrow(/https issuer/);
	});
});
