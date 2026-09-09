import { goto } from "$app/navigation";
import { page } from "$app/state";

export const gotoPage = (nextPage: number) => {
	const url = new URL(page.url);
	if (nextPage > 1) {
		url.searchParams.set("page", String(nextPage));
	} else {
		url.searchParams.delete("page");
	}
	void goto(url.pathname + url.search);
};
