<script lang="ts">
	import { resolve } from "$app/paths";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Plus from "$icon/plus";
	import Button from "$lib/components/ui/Button.svelte";
	import Segment from "$lib/components/ui/Segment.svelte";
	import SegmentedControl from "$lib/components/ui/SegmentedControl.svelte";
	import ListToolbar from "$lib/components/ui/ListToolbar.svelte";
	import TicketSearch from "$lib/components/repo/tickets/TicketSearch.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesCount from "$lib/bones/bones-loadingprimitives--count.bones.json";
	import { formatCount } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		isPull?: boolean;
		state: "open" | "closed" | "completed";
		openCount: number | Promise<number>;
		closedCount: number | Promise<number>;
		completedCount?: number | Promise<number>;
		newDisabled?: boolean;
	}

	let {
		ownerHandle,
		repoName,
		isPull = false,
		state,
		openCount,
		closedCount,
		completedCount,
		newDisabled = false
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/${isPull ? "pulls" : "issues"}`);
</script>

<ListToolbar>
	{#snippet search()}
		<TicketSearch {isPull} />
	{/snippet}

	{#snippet filters()}
		<SegmentedControl
			value={state}
			href={(value) => resolve(`${base}?state=${value}` as "/")}
			label="State"
		>
			<Segment value="open" collapsible icon={isPull ? GitPullRequest : CircleDot}>
				<span class="hidden sm:inline">{@render pendingCount(openCount)}</span>
				Open
			</Segment>
			{#if isPull}
				<Segment value="completed" collapsible icon={GitMerge}>
					<span class="hidden sm:inline">{@render pendingCount(completedCount ?? 0)}</span
					>
					Merged
				</Segment>
			{/if}
			<Segment value="closed" collapsible icon={isPull ? GitPullRequestClosed : Ban}>
				<span class="hidden sm:inline">{@render pendingCount(closedCount)}</span>
				Closed
			</Segment>
		</SegmentedControl>
	{/snippet}

	{#snippet trailing()}
		<Button
			href={resolve(`${base}/new` as "/")}
			variant="primary"
			icon={Plus}
			class="h-full"
			disabled={newDisabled}>New</Button
		>
	{/snippet}
</ListToolbar>

{#snippet pendingCount(value: number | Promise<number>)}
	<Pending>
		{#snippet skeleton()}
			<Bones capture={bonesLoadingprimitivesCount} class="inline-block w-5 align-middle" />
		{/snippet}
		{formatCount(await value)}
	</Pending>
{/snippet}
