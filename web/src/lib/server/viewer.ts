import type { RequestEvent } from "@sveltejs/kit";
import { getRequestEvent } from "$app/server";
import { CURRENT_DID_KEY } from "#lib/auth/accounts.ts";
import { isSecureRequest } from "#lib/server/github/http.ts";
import { jwtPayload } from "#lib/server/github/session.ts";

export const VIEWER_HEADER = "x-tangled-viewer";

// on https the prefix ties the cookie to our own host, so a sibling subdomain can't set it
export const viewerCookie = ({ url, request }: Pick<RequestEvent, "url" | "request">): string =>
	isSecureRequest(url, request.headers) ? "__Host-tangled.viewer" : "tangled.viewer";

export interface ViewerClaims {
	did: string;
	/** unix ms */
	issuedAt: number;
	expiresAt: number;
}

// unverified, bobbin checks the signature on every read
export const viewerClaims = (token: string | undefined): ViewerClaims | null => {
	const { sub, iat, exp } = (token && jwtPayload(token)) || {};
	if (typeof sub !== "string" || typeof iat !== "number" || typeof exp !== "number") return null;
	return { did: sub, issuedAt: iat * 1000, expiresAt: exp * 1000 };
};

// a page renders as the current account and must never get another account's private data
export const viewerToken = (event: Pick<RequestEvent, "cookies" | "url" | "request">) => {
	const token = event.cookies.get(viewerCookie(event));
	const did = event.cookies.get(CURRENT_DID_KEY);
	return token && did && viewerClaims(token)?.did === did ? token : null;
};

// outside a request nobody can say who is asking and nothing gets shared
export const sendsNoViewer = (): boolean => {
	try {
		return viewerToken(getRequestEvent()) === null;
	} catch {
		return false;
	}
};
