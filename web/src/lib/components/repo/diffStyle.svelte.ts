import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import type { Cookies } from "@sveltejs/kit";
import type { DiffStyle } from "#lib/components/repo/pierre.ts";

const currentUrl = () => page.shallow?.url ?? page.url;

const parseDiffStyle = (raw: string | null | undefined): DiffStyle | undefined =>
	raw === "unified" || raw === "split" ? raw : undefined;

export const cookieDiffStyle = (cookies: Pick<Cookies, "get">): DiffStyle | undefined =>
	parseDiffStyle(cookies.get("tangled.diffStyle"));

let chosen = $state<DiffStyle>();

export const preferredDiffStyle = (): DiffStyle => chosen ?? page.data.diffStyle ?? "unified";

export const urlDiffStyle = (): DiffStyle =>
	parseDiffStyle(currentUrl().searchParams.get("diff")) ?? preferredDiffStyle();

export const saveDiffStyle = (style: DiffStyle): void => {
	chosen = style;
	document.cookie = `tangled.diffStyle=${style}; path=/; max-age=31536000; samesite=lax`;
};

const diffStyleHref = (style: DiffStyle) => {
	const url = new URL(currentUrl().href);
	url.searchParams.set("diff", style);
	return resolve((url.pathname + url.search + url.hash) as "/");
};

export const showDiffStyle = (style: DiffStyle): void =>
	void goto(diffStyleHref(style), { shallow: true, replace: true, state: page.state });
