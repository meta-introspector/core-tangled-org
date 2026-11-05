<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import { deliberiUrl, emails } from "#fixtures/emails.ts";
	import { serviceAuth } from "#storybook/respond.ts";
	import EmailsStep from "#lib/components/welcome/EmailsStep.svelte";
	import type { Fetch } from "#lib/fetch.ts";

	const listed = [emails[0], emails[2]];

	const rows = (items: unknown[]) => Response.json({ emails: items });

	const slowRows = (async () => {
		await new Promise((resolve) => setTimeout(resolve, 400));
		return rows(listed);
	}) as unknown as Fetch;

	const { Story } = defineMeta({
		title: "Welcome/EmailsStep",
		component: EmailsStep,
		tags: ["autodocs"],
		parameters: { auth: { respond: serviceAuth } }
	});
</script>

<script lang="ts">
	let shown = $state(true);
</script>

<Story
	name="Revisiting the step"
	asChild
	play={async ({ canvasElement, userEvent }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText(listed[0].address)).toBeVisible());
		await userEvent.click(canvas.getByRole("button", { name: "Toggle step" }));
		await userEvent.click(canvas.getByRole("button", { name: "Toggle step" }));
		await expect(canvas.getByText(listed[0].address)).toBeVisible();
	}}
>
	<button type="button" onclick={() => (shown = !shown)}>Toggle step</button>
	{#if shown}
		<EmailsStep {deliberiUrl} fetcher={slowRows} />
	{/if}
</Story>

<Story
	name="Verified and unverified addresses"
	args={{
		deliberiUrl,
		fetcher: (async () => rows(listed)) as unknown as Fetch
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText("Verify your emails")).toBeVisible());
		await waitFor(() => expect(canvas.getByText(listed[0].address)).toBeVisible());
		await waitFor(() => expect(canvas.getByText("Verified")).toBeVisible());
		await waitFor(() => expect(canvas.getByText(listed[1].address)).toBeVisible());
		await waitFor(() => expect(canvas.getByText("Unverified")).toBeVisible());
		await waitFor(() => expect(canvas.queryAllByText("Emails")).toHaveLength(0));
	}}
/>

<Story
	name="No addresses yet"
	args={{
		deliberiUrl,
		fetcher: (async () => rows([])) as unknown as Fetch
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText("No emails added yet")).toBeVisible());
		await waitFor(() => expect(canvas.getByText("Add email")).toBeVisible());
	}}
/>
