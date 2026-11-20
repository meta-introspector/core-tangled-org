<script lang="ts">
	import { withoutStates } from "#lib/ticketQuery.ts";
	import TicketList from "#lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "#lib/components/repo/tickets/TicketToolbar.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import ListPanel, { listRows } from "#lib/components/ui/ListPanel.svelte";
	import repoTicketsTicketlistIssues from "#lib/bones/repo-tickets-ticketlist--issues.bones.json";
	import repoTicketsTickettoolbarIssuesOpen from "#lib/bones/repo-tickets-tickettoolbar--issues-open.bones.json";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<ListPanel>
			{#snippet toolbar()}
				<Bones capture={repoTicketsTickettoolbarIssuesOpen} />
			{/snippet}
			<Bones capture={repoTicketsTicketlistIssues} repeat={17} class={listRows} />
		</ListPanel>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<ListPanel>
		{#snippet toolbar()}
			<TicketToolbar
				repoName={repo.name}
				ownerHandle={repo.ownerHandle}
				query={data.query}
				queryError={data.queryError}
				labels={data.labelNames}
				openCount={data.openCount}
				closedCount={data.closedCount}
				completedCount={data.completedCount}
				newDisabled={Promise.resolve(data.knotInfo).then(
					(info) => info.needsUpgrade !== null
				)}
			/>
		{/snippet}

		<!-- not {#await}: a promise that already settled runs {:then} before the navigation lands, with the old page's data -->
		<Pending>
			{#snippet skeleton()}
				<Bones capture={repoTicketsTicketlistIssues} repeat={17} class={listRows} />
			{/snippet}
			{@const issues = await data.issues}
			<TicketList
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={issues}
				filtered={withoutStates(data.query) !== ""}
			/>
			<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
		</Pending>
	</ListPanel>
</Pending>
