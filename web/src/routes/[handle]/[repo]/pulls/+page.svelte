<script lang="ts">
	import TicketList from "$lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "$lib/components/repo/tickets/TicketToolbar.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoTicketsTicketlistPulls from "$lib/bones/repo-tickets-ticketlist--pulls.bones.json";
	import repoTicketsTickettoolbarPullsOpen from "$lib/bones/repo-tickets-tickettoolbar--pulls-open.bones.json";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<TabPanel padded={false} class="p-4">
			<Bones capture={repoTicketsTickettoolbarPullsOpen} />
		</TabPanel>
		<div class="mt-2">
			<Bones capture={repoTicketsTicketlistPulls} />
		</div>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<TabPanel padded={false} class="p-4">
		<TicketToolbar
			isPull
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			state={data.state}
			openCount={data.openCount}
			closedCount={data.closedCount}
			mergedCount={data.mergedCount}
		/>
	</TabPanel>

	<div class="mt-2">
		<Pending>
			{#snippet skeleton()}
				<Bones capture={repoTicketsTicketlistPulls} />
			{/snippet}
			<TicketList
				isPull
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={await data.pulls}
			/>
		</Pending>
	</div>
</Pending>
