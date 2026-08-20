<script lang="ts">
	import { resolve } from "$app/paths";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Plus from "$icon/plus";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import PullSearch from "./PullSearch.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import uiLoadingprimitivesCount from "$lib/bones/ui-loadingprimitives--count.bones.json";
	import { formatCount } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		state: "open" | "closed" | "merged";
		openCount: number | Promise<number>;
		closedCount: number | Promise<number>;
		mergedCount: number | Promise<number>;
	}

	let { ownerHandle, repoName, state, openCount, closedCount, mergedCount }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/pulls`);
</script>

<!--
	grid mirrors the appview: [group | search | new]. on mobile the search spans the
	full width on its own row while the group and new button share the row below it.
-->
<div class="grid grid-cols-[auto_1fr_auto] gap-2">
	<div class="col-span-3 sm:col-span-1 sm:col-start-2">
		<PullSearch />
	</div>

	<ButtonGroup class="sm:row-start-1">
		<Button
			href={resolve(`${base}?state=open` as "/")}
			{...segmentProps(state === "open")}
			size="small"
			icon={GitPullRequest}
		>
			<span>
				<span class="hidden sm:inline">{@render pendingCount(openCount)}</span>
				Open
			</span>
		</Button>
		<Button
			href={resolve(`${base}?state=merged` as "/")}
			{...segmentProps(state === "merged")}
			size="small"
			icon={GitMerge}
		>
			<span>
				<span class="hidden sm:inline">{@render pendingCount(mergedCount)}</span>
				Merged
			</span>
		</Button>
		<Button
			href={resolve(`${base}?state=closed` as "/")}
			{...segmentProps(state === "closed")}
			size="small"
			icon={GitPullRequestClosed}
		>
			<span>
				<span class="hidden sm:inline">{@render pendingCount(closedCount)}</span>
				Closed
			</span>
		</Button>
	</ButtonGroup>

	<Button
		href={resolve(`${base}/new` as "/")}
		variant="primary"
		size="small"
		icon={Plus}
		class="col-start-3 row-start-2 sm:row-start-1"
	>
		New
	</Button>
</div>

<!-- a boundary per count keeps the tabs clickable while a count is still loading -->
{#snippet pendingCount(value: number | Promise<number>)}
	<Pending>
		{#snippet skeleton()}
			<Bones capture={uiLoadingprimitivesCount} class="inline-block w-5 align-middle" />
		{/snippet}
		{formatCount(await value)}
	</Pending>
{/snippet}
