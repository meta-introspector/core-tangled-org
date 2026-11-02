<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Eye from "$icon/eye";
	import FileCardHeader from "#lib/components/repo/FileCardHeader.svelte";
	import Button from "#lib/components/ui/Button.svelte";

	const { Story } = defineMeta({
		title: "Repo/FileCardHeader",
		component: FileCardHeader,
		tags: ["autodocs"]
	});
</script>

{#snippet openTitle()}
	<span class="typography-monospace-small">src/index.ts</span>
{/snippet}

{#snippet sampleActions()}
	<Button variant="ghost" size="small" icon={Eye}>View file</Button>
{/snippet}

<Story name="Collapsible open" args={{ title: openTitle, actions: sampleActions }} />

<Story name="Collapsible closed" args={{ open: false, title: openTitle }} />

<Story name="Static" args={{ collapsible: false, title: openTitle }} />
