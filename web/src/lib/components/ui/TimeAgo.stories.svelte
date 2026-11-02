<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";

	const recent = "2026-07-28T08:00:00Z";

	const { Story } = defineMeta({
		title: "UI/TimeAgo",
		component: TimeAgo,
		tags: ["autodocs"],
		argTypes: {
			value: { control: "date" },
			variant: {
				control: { type: "inline-radio" },
				options: ["compact", "full"]
			}
		},
		args: { value: recent, variant: "compact" }
	});
</script>

<Story name="Compact relative time" />
<Story name="Full relative time" args={{ variant: "full" }} />
<Story
	name="Date object input"
	args={{ value: new Date(recent) }}
	play={async ({ canvasElement }) => {
		await expect(canvasElement.querySelector("time")).toHaveAttribute(
			"datetime",
			new Date(recent).toISOString()
		);
	}}
/>
<Story name="Invalid input renders nothing" args={{ value: "not-a-date" }} />
