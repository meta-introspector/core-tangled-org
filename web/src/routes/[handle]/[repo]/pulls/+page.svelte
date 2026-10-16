<script lang="ts">
	import { page } from "$app/state";
	import { withoutStates } from "#lib/ticketQuery.ts";
	import TicketList from "#lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "#lib/components/repo/tickets/TicketToolbar.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import ListPanel, { listRows } from "#lib/components/ui/ListPanel.svelte";
	import repoTicketsTicketlistPulls from "#lib/bones/repo-tickets-ticketlist--pulls.bones.json";
	import repoTicketsTickettoolbarPullsOpen from "#lib/bones/repo-tickets-tickettoolbar--pulls-open.bones.json";

	let { data } = $props();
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
				newDisabled={!repo.git}
			/>
		{/snippet}

		<Pending key={page.url.search}>
			{#snippet skeleton()}
				<Bones capture={repoTicketsTicketlistPulls} class={listRows} />
			{/snippet}
			<TicketList
				isPull={true}
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={await data.pulls}
				filtered={withoutStates(data.query) !== ""}
			/>
			<RoutePagination page={data.page} pageCount={data.pageCount} />
		</Pending>
	</ListPanel>
</Pending>
