<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import VerifyEmailCard from "$lib/components/settings/VerifyEmailCard.svelte";

	const { Story } = defineMeta({
		title: "Settings/VerifyEmailCard",
		component: VerifyEmailCard,
		tags: ["autodocs"]
	});
</script>

<Story name="Verifying" args={{ state: { kind: "verifying" } }} />

<Story
	name="Verified: a pointer back to the tab, no button"
	args={{ state: { kind: "done", email: "octostub+db937e2b@octostub.dev" } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText("Email verified")).toBeVisible());
		await waitFor(() => expect(canvas.getByText(/Return to the tab/)).toBeVisible());
		await waitFor(() => expect(canvas.queryByRole("link")).toBeNull());
	}}
/>

<Story
	name="Failed"
	args={{
		state: {
			kind: "error",
			message: "The verification link is invalid or has already been used."
		}
	}}
/>
