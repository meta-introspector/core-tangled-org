<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StepStatusIcon from "#lib/components/repo/pipelines/StepStatusIcon.svelte";
	import type { StepStatus } from "#lib/components/repo/pipelines/logs.ts";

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
<Story name="Cycling">
	{#snippet template()}
		<div class="flex items-center gap-xs font-sans typography-paragraph-regular">
			<StepStatusIcon status={cycling} />
			<span class="text-foreground-muted">{cycling}</span>
		</div>
	{/snippet}
</Story>
