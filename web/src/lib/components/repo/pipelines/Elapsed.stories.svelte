<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Elapsed from "$lib/components/repo/pipelines/Elapsed.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/Elapsed",
		component: Elapsed,
		tags: ["autodocs"],
		args: {
			start: Date.now() - 41_000,
			end: Date.now(),
			class: "text-foreground-muted tabular-nums"
		}
	});
</script>

<Story name="Finished" />

<Story name="Running" args={{ start: Date.now() - 12_000, end: undefined }} />

<Story
	name="Killed mid-step"
	args={{ start: Date.now() - 12_000, end: undefined, running: false }}
/>

<Story name="Not started" args={{ start: undefined, end: undefined }} />
