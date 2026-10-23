import { redirect } from "@sveltejs/kit";
import { createBobbinClient } from "#lib/api/client.ts";
import { httpStatusFor, settle } from "#lib/api/load.ts";
import { getProfile } from "#lib/api/records.ts";
import { loadAnnouncements, loadFeed, loadTrendingRepos } from "#lib/components/timeline/load.ts";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
	const parent = await event.parent();
	const viewer = parent.auth?.did;
	if (!viewer) return settle({ landing: true as const, Timeline: undefined });

	// imported here rather than in the template so guests never download the timeline (and
	// the modal, hovercard and tooltip css it pulls in), and so its chunk and css are in
	// before hydration; otherwise dev drops the ssr <style> first and the page flashes unstyled
	const timeline = import("#lib/components/timeline/TimelineView.svelte");
	// handled below; this keeps a redirect off the profile from leaving it unobserved
	timeline.catch(() => {});
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const missingProfile = await getProfile(ctx, viewer).then(
		() => false,
		(cause) => httpStatusFor(cause) === 404
	);
	if (missingProfile) redirect(307, "/welcome");
	const { default: Timeline } = await timeline;

	const followingOnly = event.url.searchParams.get("following") === "true";

	return settle({
		landing: false as const,
		Timeline,
		// following loads in the browser, it needs the viewer's agent
		feed: followingOnly ? undefined : loadFeed({ ctx, followingOnly, viewer }),
		trending: loadTrendingRepos(ctx),
		announcements: loadAnnouncements(event.fetch)
	});
};
