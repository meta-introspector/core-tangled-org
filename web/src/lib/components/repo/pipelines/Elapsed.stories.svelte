<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Elapsed from "./Elapsed.svelte";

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

<!-- a step that ended: the time it took, and it never moves again -->
<Story name="Finished" />

<!-- a step still going: no end frame yet, so the timer counts up every second -->
<Story name="Running" args={{ start: Date.now() - 12_000, end: undefined }} />

<!-- killed mid-step: no end frame and the run is over, so nobody knows when it died
     and nothing is shown -->
<Story
	name="Killed mid-step"
	args={{ start: Date.now() - 12_000, end: undefined, running: false }}
/>

<!-- the spindle has not reported a start -->
<Story name="Not started" args={{ start: undefined, end: undefined }} />
