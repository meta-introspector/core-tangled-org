<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import { hang } from "#storybook/respond.ts";
	import MigrationLanding from "#lib/components/migration/MigrationLanding.svelte";

	const emptyList = () => Response.json({ records: [] });

	// the first batch lands and the second never answers, so the bar sits partway
	const stallAfterFirstBatch = () => {
		let batches = 0;
		return (pathname: string) => {
			if (pathname.includes("listRecords")) return emptyList();
			return ++batches === 1 ? Response.json({}) : hang();
		};
	};

	const migrate = () => userEvent.click(screen.getByRole("button", { name: /start migration/i }));

	const { Story } = defineMeta({
		title: "Migration/MigrationLanding",
		component: MigrationLanding,
		parameters: { auth: true, layout: "fullscreen" },
		args: {
			config: {
				liarPdsUrl: "https://liar.example.test",
				liarMock: true,
				bobbinUrl: "https://bobbin.example.test"
			},
			onSignOut: () => {}
		}
	});
</script>

<Story name="Default" />

<Story
	name="Migrating"
	parameters={{ auth: { respond: stallAfterFirstBatch() } }}
	play={async () => {
		await migrate();
		await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent(/100 of 233/));
	}}
/>

<Story
	name="Needs permission"
	parameters={{ auth: { scope: "atproto repo:org.tangled.feed.star", respond: emptyList } }}
	play={async () => {
		await migrate();
		await waitFor(() =>
			expect(screen.getByRole("button", { name: /sign in again/i })).toBeVisible()
		);
	}}
/>

<Story
	name="Failed"
	play={async () => {
		await migrate();
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent(/network request failed/i)
		);
		await expect(screen.getByRole("button", { name: /try again/i })).toBeVisible();
	}}
/>
