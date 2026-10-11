<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Separator from "$lib/components/ui/Separator.svelte";

	const { Story } = defineMeta({
		title: "UI/Separator",
		component: Separator,
		tags: ["autodocs"],
		argTypes: {
			variant: {
				control: { type: "inline-radio" },
				options: ["line", "dot"]
			},
			orientation: {
				control: { type: "inline-radio" },
				options: ["horizontal", "vertical"]
			},
			class: { control: "text" }
		},
		args: {
			variant: "line",
			orientation: "horizontal"
		}
	});
</script>

<Story name="Default">
	{#snippet template(args)}
		<div class="w-64">
			<Separator {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Vertical" args={{ orientation: "vertical" }}>
	{#snippet template(args)}
		<div class="flex h-8 items-stretch gap-sm">
			<span>Before</span>
			<Separator {...args} />
			<span>After</span>
		</div>
	{/snippet}
</Story>

<Story name="Dot" args={{ variant: "dot" }}>
	{#snippet template(args)}
		<div class="flex items-center gap-xs">
			<span>Before</span>
			<Separator {...args} />
			<span>After</span>
		</div>
	{/snippet}
</Story>

<Story name="Variants">
	<div class="flex flex-col gap-md">
		<div class="w-64">
			<Separator variant="line" />
		</div>
		<div class="flex h-8 items-stretch gap-sm">
			<span>Before</span>
			<Separator variant="line" orientation="vertical" />
			<span>After</span>
		</div>
		<div class="flex items-center gap-xs">
			<span>Before</span>
			<Separator variant="dot" />
			<span>After</span>
		</div>
	</div>
</Story>

<Story name="In a metadata row">
	<div class="flex items-center gap-xs text-foreground-muted">
		<span class="typography-monospace-regular font-normal text-foreground-default">a1b2c3d</span
		>
		<Separator variant="dot" />
		<span>alice</span>
		<Separator variant="dot" />
		<span>2 hours ago</span>
	</div>
</Story>
