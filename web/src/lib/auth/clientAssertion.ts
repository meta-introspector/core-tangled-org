import type { ClientAssertionFetcher } from "@atcute/oauth-browser-client";
import { fromBase64Url } from "#lib/base64url.ts";
import { jwkThumbprint, type EcPublicJwk } from "#lib/auth/jwk.ts";

export class ClientAssertionRequestError extends Error {}

const kidKey = (jkt: string) => `tangled.assertionKid.${jkt}`;

const proofThumbprint = (proof: string) => {
	const header = JSON.parse(new TextDecoder().decode(fromBase64Url(proof.split(".")[0]))) as {
		jwk: EcPublicJwk;
	};
	return jwkThumbprint(header.jwk);
};

const readKid = (jkt: string) => {
	try {
		return localStorage.getItem(kidKey(jkt)) ?? undefined;
	} catch {
		return undefined;
	}
};

// the authorization server pins each session to the key that first signed it
const rememberKid = (jkt: string, kid: string) => {
	try {
		localStorage.setItem(kidKey(jkt), kid);
	} catch {
		// falls back to the first configured key
	}
};

export const fetchClientAssertion: ClientAssertionFetcher = async ({ aud, createDpopProof }) => {
	const url = `${location.origin}/oauth/client-assertion`;
	const proof = await createDpopProof(url);
	const jkt = await proofThumbprint(proof);
	const response = await fetch(url, {
		method: "POST",
		headers: { "content-type": "application/json", dpop: proof },
		body: JSON.stringify({ aud, kid: readKid(jkt) })
	});
	if (!response.ok) {
		const body: unknown = await response.json().catch(() => null);
		const description =
			body !== null &&
			typeof body === "object" &&
			"error_description" in body &&
			typeof body.error_description === "string"
				? body.error_description.trim()
				: "";
		throw new ClientAssertionRequestError(
			description || `Could not get a client assertion (${response.status}).`
		);
	}
	const { client_assertion, kid } = (await response.json()) as {
		client_assertion: string;
		kid: string;
	};
	rememberKid(jkt, kid);
	return {
		client_assertion,
		client_assertion_type: "urn:ietf:params:oauth:client-assertion-type:jwt-bearer"
	};
};
