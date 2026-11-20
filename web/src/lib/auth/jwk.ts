import { toBase64Url } from "#lib/base64url.ts";

export type EcPublicJwk = { kty: "EC"; crv: "P-256"; x: string; y: string };

// rfc 7638 requires these members in lexicographic order
export const jwkThumbprint = async ({ crv, kty, x, y }: EcPublicJwk) =>
	toBase64Url(
		await crypto.subtle.digest(
			"SHA-256",
			new TextEncoder().encode(JSON.stringify({ crv, kty, x, y }))
		)
	);
