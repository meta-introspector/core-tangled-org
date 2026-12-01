<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import ErrorPage from "#lib/components/shell/ErrorPage.svelte";

	const { Story } = defineMeta({ title: "Shell/Error page", component: ErrorPage });
	const updating = { status: 503, code: "SpaceUpdating" as const };
</script>

<Story
	name="Repository updating"
	args={updating}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByRole("heading", { name: /this repository is updating/i })
		).toBeVisible();
		await expect(canvas.getByText(/access to this repository is changing/i)).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Try again" })).toBeVisible();
	}}
/>

<Story
	name="Service unavailable"
	args={{ status: 503 }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole("heading", { name: /service unavailable/i })).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
	}}
/>
