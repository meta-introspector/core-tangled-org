<script lang="ts">
	import TicketList from "$lib/components/repo/tickets/TicketList.svelte";
	import TicketToolbar from "$lib/components/repo/tickets/TicketToolbar.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoTicketsTicketlistIssues from "$lib/bones/repo-tickets-ticketlist--issues.bones.json";
	import repoTicketsTickettoolbarIssuesOpen from "$lib/bones/repo-tickets-tickettoolbar--issues-open.bones.json";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";

	let { data } = $props();
</script>

<Pending>
	{#snippet skeleton()}
		<TabPanel padded={false} class="p-4">
			<Bones capture={repoTicketsTickettoolbarIssuesOpen} />
		</TabPanel>
		<div class="mt-2">
			<Bones capture={repoTicketsTicketlistIssues} repeat={17} class="flex flex-col gap-2" />
		</div>
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	<TabPanel padded={false} class="p-4">
		<TicketToolbar
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			state={data.state}
			openCount={data.openCount}
			closedCount={data.closedCount}
		/>
	</TabPanel>

	<div class="mt-2">
		<Pending>
			{#snippet skeleton()}
				<Bones
					capture={repoTicketsTicketlistIssues}
					repeat={17}
					class="flex flex-col gap-2"
				/>
			{/snippet}
			<TicketList
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				tickets={await data.issues}
			/>
		</Pending>
	</div>
</Pending>
