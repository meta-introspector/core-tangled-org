import { fromBase64Url, toBase64Url } from "#lib/base64url.ts";
import { jwkThumbprint, type EcPublicJwk } from "#lib/auth/jwk.ts";
import type { OAuthClientKey } from "#lib/server/config.ts";

const P256 = { name: "ECDSA", namedCurve: "P-256" } as const;
const ES256 = { name: "ECDSA", hash: "SHA-256" } as const;
// the reference authorization server takes assertions up to a minute old
const ASSERTION_TTL = 60;
// match the authorization server's dpop window
const PROOF_SKEW = 300;

export class ClientAssertionError extends Error {}

const isRecord = (value: unknown): value is Record<string, unknown> =>
	!!value && typeof value === "object" && !Array.isArray(value);

const decodePart = (part: string): Record<string, unknown> => {
	try {
		const value: unknown = JSON.parse(new TextDecoder().decode(fromBase64Url(part)));
		if (isRecord(value)) return value;
	} catch {}
	throw new ClientAssertionError("The DPoP proof is not a JWT.");
};

const encodePart = (value: object) => toBase64Url(new TextEncoder().encode(JSON.stringify(value)));

const isPublicJwk = (jwk: unknown): jwk is EcPublicJwk =>
	isRecord(jwk) &&
	jwk.kty === "EC" &&
	jwk.crv === "P-256" &&
	typeof jwk.x === "string" &&
	typeof jwk.y === "string" &&
	!("d" in jwk);

const publicPart = ({ kty, crv, x, y }: EcPublicJwk): EcPublicJwk => ({ kty, crv, x, y });

export const publicJwks = (keys: OAuthClientKey[]) => ({
	keys: keys.map((key) => ({ ...publicPart(key), kid: key.kid, use: "sig", alg: "ES256" }))
});

// rfc 9449 section 4.3 without nonce or replay checks because the assertion binds to the proof's key
export const verifyDpopProof = async (
	proof: string | null,
	htu: string,
	now = Date.now()
): Promise<string> => {
	const parts = proof?.split(".") ?? [];
	if (parts.length !== 3) throw new ClientAssertionError("The DPoP proof is not a JWT.");
	const [encodedHeader, encodedPayload, signature] = parts;
	const header = decodePart(encodedHeader);
	const payload = decodePart(encodedPayload);

	if (header.typ !== "dpop+jwt")
		throw new ClientAssertionError("The DPoP proof must be typed dpop+jwt.");
	if (header.alg !== "ES256")
		throw new ClientAssertionError("The DPoP proof must be signed with ES256.");
	const { jwk: key } = header;
	if (!isPublicJwk(key))
		throw new ClientAssertionError("The DPoP proof must carry a public P-256 key.");

	const verified = await crypto.subtle
		.importKey("jwk", publicPart(key), P256, false, ["verify"])
		.then((imported) =>
			crypto.subtle.verify(
				ES256,
				imported,
				fromBase64Url(signature),
				new TextEncoder().encode(`${encodedHeader}.${encodedPayload}`)
			)
		)
		.catch(() => false);
	if (!verified) throw new ClientAssertionError("The DPoP proof signature does not verify.");

	if (payload.htm !== "POST")
		throw new ClientAssertionError("The DPoP proof is for another method.");
	const target = typeof payload.htu === "string" ? URL.parse(payload.htu) : null;
	if (target === null || target.origin + target.pathname !== htu)
		throw new ClientAssertionError("The DPoP proof is for another URL.");
	if (typeof payload.jti !== "string" || payload.jti === "")
		throw new ClientAssertionError("The DPoP proof has no jti.");
	if (typeof payload.iat !== "number" || Math.abs(now / 1000 - payload.iat) > PROOF_SKEW)
		throw new ClientAssertionError(
			"The sign-in request is too old or from the future. Check your device clock and try again."
		);

	return jwkThumbprint(key);
};

// the canonical form @atproto/oauth-types holds issuers to
const isIssuer = (value: unknown): value is string => {
	const url = typeof value === "string" ? URL.parse(value) : null;
	return (
		url !== null &&
		url.protocol === "https:" &&
		url.username === "" &&
		url.password === "" &&
		url.search === "" &&
		url.hash === "" &&
		(url.pathname === "/" ? url.origin : url.href) === value
	);
};

const signingKeys = new Map<string, Promise<CryptoKey>>();

const signingKey = (key: OAuthClientKey) => {
	const id = `${key.kid} ${key.x}`;
	let imported = signingKeys.get(id);
	if (!imported) {
		imported = crypto.subtle.importKey("jwk", key, P256, false, ["sign"]);
		signingKeys.set(id, imported);
	}
	return imported;
};

// honor the caller's kid while configured because sessions pin to their initial key
export const mintClientAssertion = async (
	keys: OAuthClientKey[],
	{
		clientId,
		aud,
		jkt,
		kid,
		now = Date.now()
	}: { clientId: string; aud: unknown; jkt: string; kid?: unknown; now?: number }
) => {
	if (!isIssuer(aud)) throw new ClientAssertionError("The audience must be an https issuer.");
	const thumbprints = await Promise.all(keys.map(jwkThumbprint));
	if (thumbprints.includes(jkt))
		throw new ClientAssertionError("The DPoP proof must not be signed with a client key.");

	const key = keys.find((candidate) => candidate.kid === kid) ?? keys[0];
	const iat = Math.floor(now / 1000);
	const input = `${encodePart({ alg: "ES256", kid: key.kid, typ: "JWT" })}.${encodePart({
		iss: clientId,
		sub: clientId,
		aud,
		jti: crypto.randomUUID(),
		iat,
		exp: iat + ASSERTION_TTL,
		cnf: { jkt }
	})}`;
	const signature = await crypto.subtle.sign(
		ES256,
		await signingKey(key),
		new TextEncoder().encode(input)
	);
	return { client_assertion: `${input}.${toBase64Url(signature)}`, kid: key.kid };
};
