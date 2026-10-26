<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import EmailsStep from "#lib/components/welcome/EmailsStep.svelte";

	const slowRows = (async () => {
		await new Promise((resolve) => setTimeout(resolve, 400));
		return rows(listed);
	}) as unknown as typeof fetch;

	const { Story } = defineMeta({
		title: "Welcome/EmailsStep",
		component: EmailsStep,
		tags: ["autodocs"]
	});

	const rows = (emails: unknown[]) =>
		new Response(JSON.stringify({ emails }), {
			status: 200,
			headers: { "content-type": "application/json" }
		});

	const listed = [
		{
			address: "octostub+db937e2b@octostub.dev",
			verified: true,
			primary: true,
			createdAt: "2026-09-17T23:56:00Z"
		},
		{
			address: "octostub-secondary@octostub.dev",
			verified: false,
			primary: false,
			createdAt: "2026-09-17T23:57:00Z"
		}
	];

	const nothing = new Response(JSON.stringify({ emails: [] }), {
		status: 200,
		headers: { "content-type": "application/json" }
	});

	const respond = (pathname: string) =>
		pathname.includes("getServiceAuth")
			? new Response(JSON.stringify({ token: "stub-service-auth" }), {
					status: 200,
					headers: { "content-type": "application/json" }
				})
			: new Response("{}", {
					status: 200,
					headers: { "content-type": "application/json" }
				});
</script>

<script lang="ts">
	let shown = $state(true);
</script>

<Story
	name="Revisiting the step"
	asChild
	parameters={{ auth: { respond } }}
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
		<EmailsStep deliberiUrl="https://deliberi.test" fetcher={slowRows} />
	{/if}
</Story>

<Story
	name="Verified and unverified addresses"
	parameters={{ auth: { respond } }}
	args={{
		deliberiUrl: "https://deliberi.test",
		fetcher: (async () => rows(listed)) as unknown as typeof fetch
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText("Verify your emails")).toBeVisible());
		await waitFor(() =>
			expect(canvas.getByText("octostub+db937e2b@octostub.dev")).toBeVisible()
		);
		await waitFor(() => expect(canvas.getByText("Verified")).toBeVisible());
		await waitFor(() =>
			expect(canvas.getByText("octostub-secondary@octostub.dev")).toBeVisible()
		);
		await waitFor(() => expect(canvas.getByText("Unverified")).toBeVisible());
		await waitFor(() => expect(canvas.queryAllByText("Emails")).toHaveLength(0));
	}}
/>

<Story
	name="No addresses yet"
	parameters={{ auth: { respond } }}
	args={{
		deliberiUrl: "https://deliberi.test",
		fetcher: (async () => nothing) as unknown as typeof fetch
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText("No emails added yet")).toBeVisible());
		await waitFor(() => expect(canvas.getByText("Add email")).toBeVisible());
	}}
/>
