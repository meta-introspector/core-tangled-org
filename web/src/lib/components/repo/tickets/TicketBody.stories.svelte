<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TicketBody from "$lib/components/repo/tickets/TicketBody.svelte";

	const sampleHtml = `<p>I'd like a <code>/trending</code> view that shows more than the five repositories currently listed in the timeline sidebar.</p>
<ul><li>discover active projects</li><li>understand what's happening</li></ul>
<pre><code>curl https://tangled.org/trending</code></pre>`;

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketBody",
		component: TicketBody,
		tags: ["autodocs"],
		argTypes: {
			body: { control: "text" },
			bodyHtml: { control: "text" }
		},
		args: {
			body: "I'd like a `/trending` view.",
			bodyHtml: sampleHtml
		}
	});
</script>

<Story name="Rendered" />

<Story
	name="Plain fallback"
	args={{ body: "raw markdown that was not rendered\n\n- item one\n- item two", bodyHtml: null }}
/>

<Story name="Empty" args={{ body: "", bodyHtml: null }} />
