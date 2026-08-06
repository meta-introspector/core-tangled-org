// the profile tab bar, shared by the nav that draws it and the layout's content
// transition — both have to agree on the ids and on their left-to-right order,
// which is what decides the direction the content slides

import SquareChartGantt from "$icon/square-chart-gantt";
import BookMarked from "$icon/book-marked";
import Star from "$icon/star";
import LineSquiggle from "$icon/line-squiggle";
import Shield from "$icon/shield";
import type { TabDef } from "$lib/components/ui/Tabs.svelte";
import type { ProfileCounts } from "../types";

export const profileTabs = (handle: string, counts: ProfileCounts): TabDef[] => {
	const href = (id: string) => (id === "overview" ? `/${handle}` : `/${handle}?tab=${id}`);
	return [
		{ id: "overview", label: "Overview", icon: SquareChartGantt, href: href("overview") },
		{
			id: "repos",
			label: "Repositories",
			icon: BookMarked,
			count: counts.repos,
			href: href("repos")
		},
		{ id: "starred", label: "Starred", icon: Star, count: counts.stars, href: href("starred") },
		{
			id: "strings",
			label: "Strings",
			icon: LineSquiggle,
			count: counts.strings,
			href: href("strings")
		},
		{ id: "vouches", label: "Vouches", icon: Shield, href: href("vouches") }
	];
};
