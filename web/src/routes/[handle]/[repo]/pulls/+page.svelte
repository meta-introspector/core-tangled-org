<script lang="ts">
	import { withoutStates } from "#lib/ticketQuery.ts";
	import TicketList from "#lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "#lib/components/repo/tickets/TicketToolbar.svelte";
	import { Skeleton } from "skullet/svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import ListPanel from "#lib/components/ui/ListPanel.svelte";
	import { pulls } from "#lib/components/repo/tickets/TicketList.samples.ts";

	let { data } = $props();
</script>

{#snippet listSkeleton()}
	<Skeleton loading>
		<TicketList isPull ownerHandle="" repoName="" tickets={pulls} />
	</Skeleton>
{/snippet}

<Pending>
	{#snippet skeleton()}
		<ListPanel>
			{#snippet toolbar()}
				<Skeleton loading>
					<TicketToolbar
						isPull
						ownerHandle=""
						repoName=""
						query="is:open"
						labels={[]}
						openCount={42}
						closedCount={17}
						completedCount={86}
					/>
				</Skeleton>
			{/snippet}
			{@render listSkeleton()}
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
				{@render listSkeleton()}
			{/snippet}
			{@const pulls = await data.pulls}
			<TicketList
				isPull={true}
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={pulls}
				filtered={withoutStates(data.query) !== ""}
			/>
			<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
		</Pending>
	</ListPanel>
</Pending>
