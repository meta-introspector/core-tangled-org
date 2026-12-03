import { redirect, type RequestEvent } from "@sveltejs/kit";
import { accountCookies } from "#lib/auth/accounts.ts";
import { loginWithReturn } from "#lib/auth/guards.ts";
import { isSecureRequest } from "#lib/server/github/http.ts";

export type AccountEvent = Pick<RequestEvent, "cookies" | "url" | "request">;

export interface CurrentAccount {
	did: string;
	handle: string;
}

// unverified cookie set by the browser. use viewerToken when a read needs proof
export const currentAccount = ({ cookies, url, request }: AccountEvent): CurrentAccount | null => {
	const names = accountCookies(isSecureRequest(url, request.headers));
	const did = cookies.get(names.did);
	return did ? { did, handle: cookies.get(names.handle) ?? did } : null;
};

export const requireAuth = (event: AccountEvent): CurrentAccount => {
	const account = currentAccount(event);
	if (!account) redirect(302, loginWithReturn(event.url.pathname + event.url.search));
	return account;
};

export const requireAuthLoad = (event: AccountEvent): void => {
	requireAuth(event);
};
