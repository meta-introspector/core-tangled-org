<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import IsoStack from "#lib/components/landing/hero/IsoStack.svelte";
	import { activity } from "#lib/components/landing/stories/fixtures.ts";
	import { frame } from "#lib/components/landing/stories/frame.ts";

	// the hero's notification stack; `shown` deals the cards in
	const { Story } = defineMeta({
		title: "Landing/Visuals/IsoStack",
		component: IsoStack,
		tags: ["autodocs"],
		decorators: [frame({ center: true })],
		parameters: { layout: "fullscreen" },
		args: { notifications: activity, shown: true }
	});
</script>

<Story name="Default">
	{#snippet template(args)}
		<div style="position: relative; width: 420px; height: 420px; margin-inline: auto">
			<IsoStack {...args} />
		</div>
	{/snippet}
</Story>
<Story name="Hidden" args={{ shown: false }}>
	{#snippet template(args)}
		<div style="position: relative; width: 420px; height: 420px; margin-inline: auto">
			<IsoStack {...args} />
		</div>
	{/snippet}
</Story>
<Story name="Empty" args={{ notifications: [] }}>
	{#snippet template(args)}
		<div style="position: relative; width: 420px; height: 420px; margin-inline: auto">
			<IsoStack {...args} />
		</div>
	{/snippet}
</Story>
