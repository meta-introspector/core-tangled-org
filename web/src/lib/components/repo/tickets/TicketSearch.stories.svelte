<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketSearch from "$lib/components/repo/tickets/TicketSearch.svelte";

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketSearch",
		component: TicketSearch,
		tags: ["autodocs"],
		args: {
			isPull: false
		}
	});
</script>

<Story name="Issues">
	<div class="max-w-sm">
		<TicketSearch />
	</div>
</Story>

<Story name="Pulls">
	<div class="max-w-sm">
		<TicketSearch isPull />
	</div>
</Story>
