<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StatusText from "#lib/components/ui/StatusText.svelte";

	const { Story } = defineMeta({
		title: "UI/StatusText",
		component: StatusText,
		tags: ["autodocs"]
	});
</script>

<Story name="Pending" asChild>
	<StatusText state="pending">Loading…</StatusText>
</Story>

<Story name="Done" asChild>
	<StatusText state="done">Connected</StatusText>
</Story>
