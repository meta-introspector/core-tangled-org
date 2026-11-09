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
	import { skeletonIssues } from "#lib/components/repo/tickets/TicketList.samples.ts";

	let { data } = $props();

	const listed = $derived(joined(data.repo, data.issues));
</script>

<ListPanel>
	{#snippet toolbar()}
		<Skeleton data={data.repo} sample={chromeRepo} errorMessage={rethrow}>
			{#snippet children(repo)}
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
		</Skeleton>
	{/snippet}

	<Skeleton
		data={listed}
		sample={[chromeRepo, skeletonIssues]}
		label="Loading issues"
		errorMessage={rethrow}
	>
		{#snippet children([repo, issues])}
			<TicketList
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={issues}
				filtered={withoutStates(data.query) !== ""}
			/>
			<RoutePagination page={data.page} pageCount={data.pageCount} class="p-sm" />
		{/snippet}
	</Skeleton>
</ListPanel>
