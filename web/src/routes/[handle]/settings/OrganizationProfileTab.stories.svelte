<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import type { ProfileRecord } from "$lib/api/records";
	import OrganizationProfileTab from "$routes/[handle]/settings/OrganizationProfileTab.svelte";

	const identity = { did: "did:plc:organization-tangled", handle: "tangled.org" };
	const pds = "https://tranquil.example";
	const record: ProfileRecord = {
		$type: "sh.tangled.actor.profile",
		bluesky: true,
		isOrganization: true,
		description: "Social coding.",
		location: "Helsinki",
		links: ["https://tangled.org/"]
	};

	const installFetchMock = () => {
		const original = window.fetch;
		window.fetch = async (input, init) => {
			const url = new URL(String(input instanceof Request ? input.url : input));
			if (url.pathname === "/xrpc/blue.microcosm.identity.resolveMiniDoc")
				return Response.json({ ...identity, pds });
			return original(input, init);
		};
		return () => {
			window.fetch = original;
		};
	};

	const { Story } = defineMeta({
		title: "Settings/OrganizationProfileTab",
		component: OrganizationProfileTab,
		args: { identity, profile: null },
		parameters: { auth: true },
		beforeEach: installFetchMock
	});
</script>

<Story
	name="Profile"
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("heading", { name: "Profile" })).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Change avatar" })).toHaveAttribute(
			"href",
			`/${identity.handle}?tab=settings&section=avatar`
		);
		await expect(canvas.getByRole("textbox", { name: "Bio" })).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Delete organization" })).toBeVisible();
		for (const removed of [
			"Pronouns",
			"Vanity stats",
			"Punchcard",
			"Organization layout",
			"Interface"
		]) {
			await expect(canvas.queryByText(removed)).not.toBeInTheDocument();
		}
	}}
/>

<Story
	name="Prefilled from the stored record"
	args={{ identity, profile: record }}
	play={async ({ canvas, userEvent }) => {
		const bio = canvas.getByRole("textbox", { name: "Bio" });
		await expect(bio).toHaveValue(record.description);
		await expect(canvas.getByRole("textbox", { name: "Location" })).toHaveValue(
			record.location
		);
		await expect(canvas.getByRole("textbox", { name: "Link 1" })).toHaveValue(
			record.links?.[0]
		);
		await expect(canvas.getByRole("textbox", { name: "Link 2" })).toHaveValue("");
		await expect(canvas.getByRole("switch", { name: "Link to Bluesky account" })).toBeChecked();
		await expect(canvas.getAllByText(identity.did)[0]).toBeVisible();
		await expect(await canvas.findByText(pds)).toBeVisible();

		const [save] = canvas.getAllByRole("button", { name: "Save" });
		await expect(save).toBeDisabled();
		await expect(canvas.queryByText("Unsaved changes")).not.toBeInTheDocument();

		await userEvent.clear(bio);
		await userEvent.type(bio, "Edited.");
		await expect(save).toBeEnabled();
		await expect(canvas.getAllByText("Unsaved changes")[0]).toBeVisible();

		await userEvent.click(canvas.getAllByRole("button", { name: "Reset" })[0]);
		await expect(bio).toHaveValue(record.description);
		await expect(save).toBeDisabled();
	}}
/>
