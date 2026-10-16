import type { CategoryFilter, ReadFilter } from "#lib/components/notifications/types.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const read: ReadFilter = event.url.searchParams.get("read") === "unread" ? "unread" : "inbox";
	const requested = event.url.searchParams.get("category");
	const category: CategoryFilter =
		requested === "work" || requested === "social" ? requested : "all";

	return {
		readFilter: read,
		categoryFilter: category,
		deliberiUrl: parent.publicConfig.deliberiUrl,
		bobbinUrl: parent.publicConfig.bobbinUrl
	};
};
