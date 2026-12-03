import { resolve } from "$app/paths";

export const loginWithReturn = (returnUrl: string): string =>
	`/login?return_url=${encodeURIComponent(returnUrl)}`;

export const loginHrefFor = (url: Pick<URL, "pathname" | "search">) =>
	resolve(loginWithReturn(url.pathname + url.search) as "/login");
