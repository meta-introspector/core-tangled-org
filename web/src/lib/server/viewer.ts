import type { Cookies } from "@sveltejs/kit";
import { getRequestEvent } from "$app/server";
import { CURRENT_DID_KEY } from "#lib/auth/accounts.ts";
import { jwtPayload } from "#lib/server/github/session.ts";

export const VIEWER_COOKIE = "tangled.viewer";
export const VIEWER_HEADER = "x-tangled-viewer";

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
export const viewerToken = (cookies: Cookies): string | null => {
	const token = cookies.get(VIEWER_COOKIE);
	const did = cookies.get(CURRENT_DID_KEY);
	return token && did && viewerClaims(token)?.did === did ? token : null;
};

// outside a request nobody can say who is asking and nothing gets shared
export const sendsNoViewer = (): boolean => {
	try {
		return viewerToken(getRequestEvent().cookies) === null;
	} catch {
		return false;
	}
};
