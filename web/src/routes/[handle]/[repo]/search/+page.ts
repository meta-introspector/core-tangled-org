import type { PageLoad } from "./$types";

// the search itself is client-side
export const load: PageLoad = (event) => ({
	query: event.url.searchParams.get("q") ?? ""
});
