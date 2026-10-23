import { buildUrl, toResponseError } from "#lib/api/_request.ts";
import { nsidOf } from "#lib/api/syntax.ts";
import { sentence } from "#lib/format.ts";

const BEGIN_SIGNUP = nsidOf("org.tangled.temp.account.beginSignup");
const RESEND_SIGNUP = nsidOf("org.tangled.temp.account.resendSignup");
const GET_SIGNUP = nsidOf("org.tangled.temp.account.getSignup");
const COMPLETE_SIGNUP = nsidOf("org.tangled.temp.account.completeSignup");

const SERVER_FAILURE = "Unable to reach the sign-up service. Try again in a moment.";

export class SignupError extends Error {
	constructor(
		message: string,
		readonly code?: string
	) {
		super(message);
	}
}

const signupError = async (response: Response, fallback: string): Promise<SignupError> => {
	if (response.status >= 500) return new SignupError(SERVER_FAILURE);
	const err = await toResponseError(response);
	// "XRPCError" is toResponseError's sentinel for non-JSON bodies, not a service code
	const code = err.error && err.error !== "XRPCError" ? err.error : undefined;
	if (err.description) return new SignupError(sentence(err.description), code);
	return new SignupError(code ?? fallback, code);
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
		throw await signupError(
			response,
			`Unable to start sign-up (HTTP ${response.status}). Try again in a moment.`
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
		throw await signupError(
			response,
			`Unable to resend the email (HTTP ${response.status}). Try again in a moment.`
		);
	}
};

export const getSignup = async (
	serviceUrl: string,
	token: string,
	fetchFn: typeof globalThis.fetch = fetch
): Promise<{ email: string }> => {
	const response = await fetchFn(buildUrl(serviceUrl, GET_SIGNUP, { token }), {
		headers: { accept: "application/json" }
	});
	if (!response.ok) {
		throw await signupError(
			response,
			`Unable to check the sign-up link (HTTP ${response.status}).`
		);
	}
	const body: unknown = await response.json().catch(() => null);
	const email = (body as { email?: unknown } | null)?.email;
	if (typeof email !== "string") {
		throw new SignupError("Unable to check the sign-up link. Try again in a moment.");
	}
	return { email };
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
		throw await signupError(
			response,
			`Unable to create the account (HTTP ${response.status}). Try again in a moment.`
		);
	}
	// a successful signup must return both fields; anything else is a broken
	// response, and the pages must not render "Account created" for it
	const body: unknown = await response.json().catch(() => null);
	const did = (body as { did?: unknown } | null)?.did;
	const handle = (body as { handle?: unknown } | null)?.handle;
	if (typeof did !== "string" || typeof handle !== "string") {
		throw new Error("Unable to create the account. Try again in a moment.");
	}
	return { did, handle };
};
