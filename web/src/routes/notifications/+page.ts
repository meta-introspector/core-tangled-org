import { notifications } from "$lib/components/notifications/mock";
import type { ReadFilter } from "$lib/components/notifications/types";
import type { PageLoad } from "./$types";

// org.tangled.temp.notification.listNotifications already serves this page's
// data, but it returns at-uris where the rows need a repo name, an issue number
// and a title. until something hydrates those, the fixtures stand in.
export const load: PageLoad = (event) => {
	const read: ReadFilter = event.url.searchParams.get("read") === "unread" ? "unread" : "inbox";
	const requested = event.url.searchParams.get("category");
	const category = requested === "work" || requested === "social" ? requested : "all";

	return { notifications, readFilter: read, categoryFilter: category };
};
