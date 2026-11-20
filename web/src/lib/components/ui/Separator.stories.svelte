<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Separator from "#lib/components/ui/Separator.svelte";

	const { Story } = defineMeta({
		title: "UI/Separator",
		component: Separator,
		tags: ["autodocs"],
		argTypes: {
			orientation: {
				control: { type: "inline-radio" },
				options: ["horizontal", "vertical"]
			},
			class: { control: "text" }
		},
		args: {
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
