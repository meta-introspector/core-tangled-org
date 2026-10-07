<script lang="ts">
	import { resolve } from "$app/paths";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Plus from "$icon/plus";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentLabel, segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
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
	}

	let {
		ownerHandle,
		repoName,
		isPull = false,
		state,
		openCount,
		closedCount,
		completedCount
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/${isPull ? "pulls" : "issues"}`);
</script>

<ListToolbar>
	{#snippet search()}
		<TicketSearch {isPull} />
	{/snippet}

	{#snippet filters()}
		<ButtonGroup segmented>
			<Button
				href={resolve(`${base}?state=open` as "/")}
				{...segmentProps(state === "open", true)}
				icon={isPull ? GitPullRequest : CircleDot}
			>
				<span class={segmentLabel(state === "open")}>
					<span class="hidden sm:inline">{@render pendingCount(openCount)}</span>
					Open
				</span>
			</Button>
			{#if isPull}
				<Button
					href={resolve(`${base}?state=completed` as "/")}
					{...segmentProps(state === "completed", true)}
					icon={GitMerge}
				>
					<span class={segmentLabel(state === "completed")}>
						<span class="hidden sm:inline"
							>{@render pendingCount(completedCount ?? 0)}</span
						>
						Merged
					</span>
				</Button>
			{/if}
			<Button
				href={resolve(`${base}?state=closed` as "/")}
				{...segmentProps(state === "closed", true)}
				icon={isPull ? GitPullRequestClosed : Ban}
			>
				<span class={segmentLabel(state === "closed")}>
					<span class="hidden sm:inline">{@render pendingCount(closedCount)}</span>
					Closed
				</span>
			</Button>
		</ButtonGroup>
	{/snippet}

	{#snippet trailing()}
		<Button href={resolve(`${base}/new` as "/")} variant="primary" icon={Plus} class="h-full"
			>New</Button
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
