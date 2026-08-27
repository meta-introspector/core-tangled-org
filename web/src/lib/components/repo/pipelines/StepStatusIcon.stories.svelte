<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StepStatusIcon from "./StepStatusIcon.svelte";
	import type { StepStatus } from "./logs";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/StepStatusIcon",
		component: StepStatusIcon,
		tags: ["autodocs"],
		args: {
			status: "done" as const
		}
	});
</script>

<script lang="ts">
	// the pop only fires on a status change, so a still frame can never show it
	const order: StepStatus[] = ["pending", "active", "done", "error"];
	let index = $state(0);
	const cycling = $derived(order[index]);

	$effect(() => {
		const timer = setInterval(() => (index = (index + 1) % order.length), 1200);
		return () => clearInterval(timer);
	});
</script>

<Story name="Pending" args={{ status: "pending" }} />
<Story name="Active" args={{ status: "active" }} />
<Story name="Done" args={{ status: "done" }} />
<Story name="Error" args={{ status: "error" }} />
<!-- walks the four states on a timer so the tick and the cross can be seen arriving -->
<Story name="Cycling">
	{#snippet template()}
		<div class="flex items-center gap-2 font-sans typography-paragraph-regular">
			<StepStatusIcon status={cycling} />
			<span class="text-foreground-muted">{cycling}</span>
		</div>
	{/snippet}
</Story>
