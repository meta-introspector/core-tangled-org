import { buildUrl, toResponseError } from "#lib/api/_request.ts";
import { nsidOf } from "#lib/api/syntax.ts";

const BEGIN_SIGNUP = nsidOf("org.tangled.temp.account.beginSignup");
const RESEND_SIGNUP = nsidOf("org.tangled.temp.account.resendSignup");
const COMPLETE_SIGNUP = nsidOf("org.tangled.temp.account.completeSignup");

const SERVER_FAILURE = "Unable to reach the signup service. Try again in a moment.";

const sentence = (text: string): string => {
	const trimmed = text.trim();
	const capitalized = trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
	return /[.!?]$/.test(capitalized) ? capitalized : `${capitalized}.`;
};

const errorMessage = async (response: Response, fallback: string): Promise<string> => {
	if (response.status >= 500) return SERVER_FAILURE;
	const err = await toResponseError(response);
	if (err.description) return sentence(err.description);
	// "XRPCError" is toResponseError's sentinel for non-JSON bodies, not a service code
	if (err.error && err.error !== "XRPCError") return err.error;
	return fallback;
};

// open endpoints: no service auth, the turnstile challenge guards beginSignup
export const beginSignup = async (
	serviceUrl: string,
	email: string,
	turnstileToken: string,
	fetchFn: typeof globalThis.fetch = fetch
): Promise<void> => {
	const response = await fetchFn(buildUrl(serviceUrl, BEGIN_SIGNUP), {
		method: "POST",
		headers: { "content-type": "application/json", accept: "application/json" },
		body: JSON.stringify({ email, turnstileToken })
	});
	if (!response.ok) {
		throw new Error(
			await errorMessage(response, `Could not begin signup (HTTP ${response.status}).`)
		);
	}
};

export const resendSignup = async (
	serviceUrl: string,
	email: string,
	fetchFn: typeof globalThis.fetch = fetch
): Promise<void> => {
	const response = await fetchFn(buildUrl(serviceUrl, RESEND_SIGNUP), {
		method: "POST",
		headers: { "content-type": "application/json", accept: "application/json" },
		body: JSON.stringify({ email })
	});
	if (!response.ok) {
		throw new Error(
			await errorMessage(response, `Could not resend the email (HTTP ${response.status}).`)
		);
	}
};

export const completeSignup = async (
	serviceUrl: string,
	token: string,
	username: string,
	password: string,
	fetchFn: typeof globalThis.fetch = fetch
): Promise<{ did: string; handle: string }> => {
	const response = await fetchFn(buildUrl(serviceUrl, COMPLETE_SIGNUP), {
		method: "POST",
		headers: { "content-type": "application/json", accept: "application/json" },
		body: JSON.stringify({ token, username, password })
	});
	if (!response.ok) {
		throw new Error(
			await errorMessage(response, `Could not complete signup (HTTP ${response.status}).`)
		);
	}
	// a successful signup must return both fields; anything else is a broken
	// response, and the pages must not render "Account created" for it
	const body: unknown = await response.json().catch(() => null);
	const did = (body as { did?: unknown } | null)?.did;
	const handle = (body as { handle?: unknown } | null)?.handle;
	if (typeof did !== "string" || typeof handle !== "string") {
		throw new Error("Could not complete signup: the service returned an invalid response.");
	}
	return { did, handle };
};
