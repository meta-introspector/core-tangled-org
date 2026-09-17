<script lang="ts">
	import SquareChartGantt from "$icon/square-chart-gantt";
	import CircleDot from "$icon/circle-dot";
	import GitPullRequest from "$icon/git-pull-request";
	import Layers2 from "$icon/layers-2";
	import Settings from "$icon/settings";
	import Tabs, { type TabDef } from "$lib/components/ui/Tabs.svelte";
	import type { RepoAccess } from "$lib/api/access";
	import type { RepoCounts, RepoInfo } from "$lib/components/repo/types";

	interface Props {
		repo: RepoInfo;
		counts: RepoCounts | Promise<RepoCounts>;
		access: RepoAccess | Promise<RepoAccess>;
		active: string;
	}

	let { repo, counts, access: accessField, active }: Props = $props();

	const access = $derived(await accessField);

	const base = $derived(`/${repo.ownerHandle}/${repo.name}`);

	type TabCounts = {
		issues: number | Promise<number | undefined>;
		pulls: number | Promise<number | undefined>;
	};

	const splitCounts = new WeakMap<Promise<RepoCounts>, TabCounts>();

	const resolvedCounts = $derived.by<TabCounts>(() => {
		if (typeof counts === "object" && counts !== null && "then" in counts) {
			const pending = counts as Promise<RepoCounts>;
			let split = splitCounts.get(pending);
			if (!split) {
				split = {
					issues: pending.then((c) => c.issues),
					pulls: pending.then((c) => c.pulls)
				};
				splitCounts.set(pending, split);
			}
			return split;
		}
		const settled = counts as RepoCounts;
		return { issues: settled.issues, pulls: settled.pulls };
	});

	const tabs = $derived<TabDef[]>([
		{ id: "overview", label: "Overview", icon: SquareChartGantt, href: base },
		{
			id: "issues",
			label: "Issues",
			icon: CircleDot,
			count: resolvedCounts.issues,
			href: `${base}/issues`
		},
		{
			id: "pulls",
			label: "Pulls",
			icon: GitPullRequest,
			count: resolvedCounts.pulls,
			href: `${base}/pulls`
		},
		{ id: "pipelines", label: "Pipelines", icon: Layers2, href: `${base}/pipelines` },
		...(access.canPush
			? [{ id: "settings", label: "Settings", icon: Settings, href: `${base}/settings` }]
			: [])
	]);
</script>

<Tabs overlapBottom={true} {tabs} {active} label="repository sections" />
