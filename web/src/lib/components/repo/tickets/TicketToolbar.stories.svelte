<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketToolbar from "$lib/components/repo/tickets/TicketToolbar.svelte";

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketToolbar",
		component: TicketToolbar,
		tags: ["autodocs"],
		argTypes: {
			state: {
				control: { type: "inline-radio" },
				options: ["open", "completed", "closed"]
			},
			openCount: { control: "number" },
			closedCount: { control: "number" },
			completedCount: { control: "number" }
		},
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			state: "open",
			openCount: 285,
			closedCount: 128
		}
	});
</script>

<Story name="Issues Open" />
<Story name="Issues Closed" args={{ state: "closed" }} />
<Story
	name="Pulls Open"
	args={{ isPull: true, state: "open", openCount: 42, closedCount: 17, completedCount: 86 }}
/>
<Story
	name="Pulls Merged"
	args={{ isPull: true, state: "completed", openCount: 42, closedCount: 17, completedCount: 86 }}
/>
<Story
	name="Pulls Closed"
	args={{ isPull: true, state: "closed", openCount: 42, closedCount: 17, completedCount: 86 }}
/>
