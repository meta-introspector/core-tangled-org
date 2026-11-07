import { goto } from "$app/navigation";
import { page } from "$app/state";
import { resolve } from "$app/paths";
import { pageParam } from "#lib/pagination.ts";

const currentUrl = () => page.shallow?.url ?? page.url;

export const pageHref = (nextPage: number) => {
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- built and read once, never state
	const url = new URL(currentUrl().href);
	if (nextPage > 1) {
		url.searchParams.set("page", String(nextPage));
	} else {
		url.searchParams.delete("page");
	}
	return resolve((url.pathname + url.search) as "/");
};

export const currentPage = () => pageParam(currentUrl());

export const pushPage = (nextPage: number) => void goto(pageHref(nextPage), { shallow: true });

export const replacePage = (nextPage: number) =>
	void goto(pageHref(nextPage), { shallow: true, replace: true });
