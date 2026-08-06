// the repository tab bar, shared by the nav that draws it and the layout's
// content transition — both have to agree on the ids and on their left-to-right
// order, which is what decides the direction the content slides

import SquareChartGantt from "$icon/square-chart-gantt";
import CircleDot from "$icon/circle-dot";
import GitPullRequest from "$icon/git-pull-request";
import Layers2 from "$icon/layers-2";
import Settings from "$icon/settings";
import type { TabDef } from "$lib/components/ui/Tabs.svelte";
import type { RepoCounts, RepoInfo } from "./types";

export const repoTabs = (repo: RepoInfo, counts: RepoCounts): TabDef[] => {
	const base = `/${repo.ownerHandle}/${repo.name}`;
	return [
		{ id: "overview", label: "Overview", icon: SquareChartGantt, href: base },
		{
			id: "issues",
			label: "Issues",
			icon: CircleDot,
			count: counts.issues,
			href: `${base}/issues`
		},
		{
			id: "pulls",
			label: "Pulls",
			icon: GitPullRequest,
			count: counts.pulls,
			href: `${base}/pulls`
		},
		{ id: "pipelines", label: "Pipelines", icon: Layers2, href: `${base}/pipelines` },
		// todo: only show this to collaborators — needs the viewer's push access on
		// RepoInfo, which the layout load doesn't resolve yet
		{ id: "settings", label: "Settings", icon: Settings, href: `${base}/settings` }
	];
};
