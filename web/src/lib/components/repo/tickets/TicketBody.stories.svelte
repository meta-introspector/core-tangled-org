<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketBody from "#lib/components/repo/tickets/TicketBody.svelte";

	const sample = `I'd like a \`/trending\` view that shows more than the five repositories currently listed in the timeline sidebar.

- discover active projects
- understand what's happening

\`\`\`
curl https://tangled.org/trending
\`\`\``;

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketBody",
		component: TicketBody,
		tags: ["autodocs"],
		argTypes: {
			body: { control: "text" }
		},
		args: {
			body: sample,
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" }
		}
	});
</script>

<Story name="Rendered" />

<Story name="Empty" args={{ body: "" }} />
