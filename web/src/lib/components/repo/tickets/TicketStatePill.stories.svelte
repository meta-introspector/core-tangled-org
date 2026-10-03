<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketStatePill from "$lib/components/repo/tickets/TicketStatePill.svelte";

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketStatePill",
		component: TicketStatePill,
		tags: ["autodocs"],
		argTypes: {
			state: {
				control: { type: "inline-radio" },
				options: ["open", "closed", "completed"]
			}
		},
		args: {
			isPull: false,
			state: "open"
		}
	});
</script>

<Story name="Issue Open" />
<Story name="Issue Closed" args={{ state: "closed" }} />
<Story name="Issue Completed" args={{ state: "completed" }} />
<Story name="PR Open" args={{ isPull: true, state: "open" }} />
<Story name="PR Closed" args={{ isPull: true, state: "closed" }} />
<Story name="PR Merged" args={{ isPull: true, state: "completed" }} />
