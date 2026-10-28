import { goto } from "$app/navigation";
import { page } from "$app/state";
import { resolve } from "$app/paths";
import { pageParam } from "#lib/pagination.ts";

const currentUrl = () => page.shallow?.url ?? page.url;

const pageHref = (nextPage: number) => {
	const url = new URL(currentUrl().href);
	if (nextPage > 1) {
		url.searchParams.set("page", String(nextPage));
	} else {
		url.searchParams.delete("page");
	}
	return resolve((url.pathname + url.search) as "/");
};

export const currentPage = () => pageParam(currentUrl());

export const gotoPage = (nextPage: number) => void goto(pageHref(nextPage));

export const pushPage = (nextPage: number) => void goto(pageHref(nextPage), { shallow: true });

export const replacePage = (nextPage: number) =>
	void goto(pageHref(nextPage), { shallow: true, replace: true });
