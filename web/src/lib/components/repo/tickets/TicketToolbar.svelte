<script lang="ts">
	import { resolve } from "$app/paths";
	import Ban from "$icon/ban";
	import CircleCheck from "$icon/circle-check";
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Plus from "$icon/plus";
	import Button from "#lib/components/ui/Button.svelte";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import ListToolbar from "#lib/components/ui/ListToolbar.svelte";
	import TicketSearch from "#lib/components/repo/tickets/TicketSearch.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesCount from "#lib/bones/bones-loadingprimitives--count.bones.json";
	import { formatCount } from "#lib/format.ts";
	import { activeState, withState, type TicketState } from "#lib/ticketQuery.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		isPull?: boolean;
		/** the search text that sets the active tab */
		query: string;
		queryError?: string | null | Promise<string | null>;
		labels?: readonly string[] | Promise<readonly string[]>;
		openCount: number | Promise<number>;
		closedCount: number | Promise<number>;
		completedCount?: number | Promise<number>;
		newDisabled?: boolean | Promise<boolean>;
	}

	let {
		ownerHandle,
		repoName,
		isPull = false,
		query,
		queryError = null,
		labels = [],
		openCount,
		closedCount,
		completedCount,
		newDisabled = false
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/${isPull ? "pulls" : "issues"}`);
	const active = $derived<TicketState | "">(activeState(query) ?? "");
	let labelNames = $state<readonly string[]>([]);
	let error = $state<string | null>(null);
	let newBlocked = $state(false);
	$effect(() => {
		let live = true;
		error = null;
		void Promise.resolve(labels).then((next) => live && (labelNames = next));
		void Promise.resolve(queryError).then((next) => live && (error = next));
		void Promise.resolve(newDisabled).then((next) => live && (newBlocked = next));
		return () => {
			live = false;
		};
	});

	const tabHref = (state: TicketState | "") =>
		resolve(
			`${base}?q=${encodeURIComponent(withState(query, state || "open", isPull))}` as "/"
		);
</script>

<ListToolbar>
	{#snippet search()}
		<TicketSearch {query} {isPull} labels={labelNames} {error} />
	{/snippet}

	{#snippet filters()}
		<SegmentedControl value={active} href={tabHref} label="State">
			<Segment value="open" collapsible icon={isPull ? GitPullRequest : CircleDot}>
				<span class="hidden sm:inline">{@render pendingCount(openCount)}</span>
				Open
			</Segment>
			<Segment value="completed" collapsible icon={isPull ? GitMerge : CircleCheck}>
				<span class="hidden sm:inline">{@render pendingCount(completedCount ?? 0)}</span>
				{isPull ? "Merged" : "Completed"}
			</Segment>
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
			disabled={newBlocked}>New</Button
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
