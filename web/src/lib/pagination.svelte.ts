import { goto } from "$app/navigation";
import { page } from "$app/state";
import { resolve } from "$app/paths";
import { SvelteURL } from "svelte/reactivity";

export const gotoPage = (nextPage: number) => {
	const url = new SvelteURL(page.url.href);
	if (nextPage > 1) {
		url.searchParams.set("page", String(nextPage));
	} else {
		url.searchParams.delete("page");
	}
	void goto(resolve((url.pathname + url.search) as "/"));
};
