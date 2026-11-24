<script lang="ts">
	import { withoutStates } from "#lib/ticketQuery.ts";
	import TicketList from "#lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "#lib/components/repo/tickets/TicketToolbar.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import ListPanel, { listRows } from "#lib/components/ui/ListPanel.svelte";
	import repoTicketsTicketlistPulls from "#lib/bones/repo-tickets-ticketlist--pulls.bones.json";
	import repoTicketsTickettoolbarPullsOpen from "#lib/bones/repo-tickets-tickettoolbar--pulls-open.bones.json";
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";

	let { data } = $props();

	let heads = $state<Record<string, string>>({});
	const statuses = liveCommitStatuses(() => {
		const source = data.heads;
		return Promise.all([data.repo, source]).then(([repo, resolved]) => {
			if (source === data.heads) heads = resolved;
			return { repo, shas: Object.values(resolved) };
		});
	});
	const pipelines = $derived(
		Object.fromEntries(
			Object.entries(heads).flatMap(([rkey, sha]): [string, PipelineSummary][] =>
				statuses[sha] ? [[rkey, statuses[sha]]] : []
			)
		)
	);
</script>

<Pending>
	{#snippet skeleton()}
		<ListPanel>
			{#snippet toolbar()}
				<Bones capture={repoTicketsTickettoolbarPullsOpen} />
			{/snippet}
			<Bones capture={repoTicketsTicketlistPulls} class={listRows} />
		</ListPanel>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<ListPanel>
		{#snippet toolbar()}
			<TicketToolbar
				isPull={true}
				repoName={repo.name}
				ownerHandle={repo.ownerHandle}
				query={data.query}
				queryError={data.queryError}
				labels={data.labelNames}
				openCount={data.openCount}
				closedCount={data.closedCount}
				completedCount={data.completedCount}
				newDisabled={!repo.git ||
					Promise.resolve(data.knotInfo).then((info) => info.needsUpgrade !== null)}
			/>
		{/snippet}

		<!-- not {#await}: a promise that already settled runs {:then} before the navigation lands, with the old page's data -->
		<Pending>
			{#snippet skeleton()}
				<Bones capture={repoTicketsTicketlistPulls} class={listRows} />
			{/snippet}
			{@const pulls = await data.pulls}
			<TicketList
				isPull={true}
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={pulls}
				{pipelines}
				filtered={withoutStates(data.query) !== ""}
			/>
			<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
		</Pending>
	</ListPanel>
</Pending>
