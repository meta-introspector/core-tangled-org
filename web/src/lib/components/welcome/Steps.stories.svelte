<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent } from "storybook/test";
	import Steps from "#lib/components/welcome/Steps.svelte";
	import { WELCOME_STEPS } from "#lib/components/welcome/steps.ts";

	const { Story } = defineMeta({
		title: "Welcome/Steps",
		component: Steps,
		tags: ["autodocs"]
	});
</script>

<script lang="ts">
	let current = $state(0);
</script>

<Story
	name="Keyboard navigation"
	asChild
	play={async ({ canvas }) => {
		const first = canvas.getByRole("button", { name: /Step 1 of/ });
		first.focus();
		for (let step = 2; step <= WELCOME_STEPS.length; step++) {
			await userEvent.keyboard("{ArrowRight}");
			await expect(
				canvas.getByRole("button", { name: new RegExp(`Step ${step} of`) })
			).toHaveFocus();
		}
	}}
>
	<Steps
		items={WELCOME_STEPS}
		{current}
		furthest={WELCOME_STEPS.length - 1}
		complete={current === WELCOME_STEPS.length - 1}
		onSelect={(index) => (current = index)}
	/>
</Story>
