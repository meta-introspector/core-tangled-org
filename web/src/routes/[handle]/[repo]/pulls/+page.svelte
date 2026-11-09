<script lang="ts">
	import { withoutStates } from "#lib/ticketQuery.ts";
	import { joined } from "#lib/joined.ts";
	import TicketList from "#lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "#lib/components/repo/tickets/TicketToolbar.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import RoutePagination from "#lib/components/ui/RoutePagination.svelte";
	import ListPanel from "#lib/components/ui/ListPanel.svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import { skeletonPulls } from "#lib/components/repo/tickets/TicketList.samples.ts";

	let { data } = $props();

	const listed = $derived(joined(data.repo, data.pulls));
</script>

<ListPanel>
	{#snippet toolbar()}
		<Skeleton data={data.repo} sample={chromeRepo} errorMessage={rethrow}>
			{#snippet children(repo)}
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
		</Skeleton>
	{/snippet}

	<Skeleton
		data={listed}
		sample={[chromeRepo, skeletonPulls]}
		label="Loading pulls"
		errorMessage={rethrow}
	>
		{#snippet children([repo, pulls])}
			<TicketList
				isPull={true}
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={pulls}
				filtered={withoutStates(data.query) !== ""}
			/>
			<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
		{/snippet}
	</Skeleton>
</ListPanel>
