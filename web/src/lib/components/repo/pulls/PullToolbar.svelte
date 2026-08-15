<script lang="ts">
	import { routePath } from "$lib/routes";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Plus from "$icon/plus";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import PullSearch from "./PullSearch.svelte";
	import { formatCount } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		state: "open" | "closed" | "merged";
		openCount: number;
		closedCount: number;
		mergedCount: number;
	}

	let { ownerHandle, repoName, state, openCount, closedCount, mergedCount }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/pulls`);
</script>

<!--
	this grid has the same layout as the appview: group, search, new. on a mobile screen,
	the search spans the full row width alone, while the group and the new button share
	the row below it.
-->
<div class="grid grid-cols-[auto_1fr_auto] gap-2">
	<div class="col-span-3 sm:col-span-1 sm:col-start-2">
		<PullSearch />
	</div>

	<ButtonGroup class="sm:row-start-1">
		<Button
			href={routePath(`${base}?state=open`)}
			{...segmentProps(state === "open")}
			size="small"
			icon={GitPullRequest}
		>
			<span>
				<span class="hidden sm:inline">{formatCount(openCount)}</span>
				Open
			</span>
		</Button>
		<Button
			href={routePath(`${base}?state=merged`)}
			{...segmentProps(state === "merged")}
			size="small"
			icon={GitMerge}
		>
			<span>
				<span class="hidden sm:inline">{formatCount(mergedCount)}</span>
				Merged
			</span>
		</Button>
		<Button
			href={routePath(`${base}?state=closed`)}
			{...segmentProps(state === "closed")}
			size="small"
			icon={GitPullRequestClosed}
		>
			<span>
				<span class="hidden sm:inline">{formatCount(closedCount)}</span>
				Closed
			</span>
		</Button>
	</ButtonGroup>

	<Button
		href={routePath(`${base}/new`)}
		variant="primary"
		size="small"
		icon={Plus}
		class="col-start-3 row-start-2 sm:row-start-1"
	>
		New
	</Button>
</div>
