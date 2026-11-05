<script lang="ts">
	import { withoutStates } from "#lib/ticketQuery.ts";
	import TicketList from "#lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "#lib/components/repo/tickets/TicketToolbar.svelte";
	import { Skeleton } from "skullet/svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import ListPanel from "#lib/components/ui/ListPanel.svelte";
	import { skeletonIssues } from "#lib/components/repo/tickets/TicketList.samples.ts";

	let { data } = $props();
</script>

{#snippet listSkeleton()}
	<Skeleton loading>
		<TicketList ownerHandle="" repoName="" tickets={skeletonIssues} />
	</Skeleton>
{/snippet}

<Pending>
	{#snippet skeleton()}
		<ListPanel>
			{#snippet toolbar()}
				<Skeleton loading>
					<TicketToolbar
						ownerHandle=""
						repoName=""
						query="is:open"
						labels={[]}
						openCount={285}
						closedCount={128}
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
				repoName={repo.name}
				ownerHandle={repo.ownerHandle}
				query={data.query}
				queryError={data.queryError}
				labels={data.labelNames}
				openCount={data.openCount}
				closedCount={data.closedCount}
				newDisabled={Promise.resolve(data.knotInfo).then(
					(info) => info.needsUpgrade !== null
				)}
			/>
		{/snippet}

		<!-- not {#await}: a promise that already settled runs {:then} before the navigation lands, with the old page's data -->
		<Pending>
			{#snippet skeleton()}
				{@render listSkeleton()}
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
