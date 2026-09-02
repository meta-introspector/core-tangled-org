<script lang="ts">
	import { resolve } from "$app/paths";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Plus from "$icon/plus";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import TicketSearch from "$lib/components/repo/tickets/TicketSearch.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesCount from "$lib/bones/bones-loadingprimitives--count.bones.json";
	import { formatCount } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		isPull?: boolean;
		state: "open" | "closed" | "merged";
		openCount: number | Promise<number>;
		closedCount: number | Promise<number>;
		mergedCount?: number | Promise<number>;
	}

	let {
		ownerHandle,
		repoName,
		isPull = false,
		state,
		openCount,
		closedCount,
		mergedCount
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/${isPull ? "pulls" : "issues"}`);
</script>

<div class="grid grid-cols-[auto_1fr_auto] gap-2">
	<div class="col-span-3 sm:col-span-1 sm:col-start-2">
		<TicketSearch {isPull} />
	</div>

	<ButtonGroup class="sm:row-start-1">
		<Button
			href={resolve(`${base}?state=open` as "/")}
			{...segmentProps(state === "open")}
			size="small"
			icon={isPull ? GitPullRequest : CircleDot}
		>
			<span>
				<span class="hidden sm:inline">{@render pendingCount(openCount)}</span>
				Open
			</span>
		</Button>
		{#if isPull}
			<Button
				href={resolve(`${base}?state=merged` as "/")}
				{...segmentProps(state === "merged")}
				size="small"
				icon={GitMerge}
			>
				<span>
					<span class="hidden sm:inline">{@render pendingCount(mergedCount ?? 0)}</span>
					Merged
				</span>
			</Button>
		{/if}
		<Button
			href={resolve(`${base}?state=closed` as "/")}
			{...segmentProps(state === "closed")}
			size="small"
			icon={isPull ? GitPullRequestClosed : Ban}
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

{#snippet pendingCount(value: number | Promise<number>)}
	<Pending>
		{#snippet skeleton()}
			<Bones capture={bonesLoadingprimitivesCount} class="inline-block w-5 align-middle" />
		{/snippet}
		{formatCount(await value)}
	</Pending>
{/snippet}
