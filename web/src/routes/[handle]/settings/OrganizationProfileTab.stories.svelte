<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import OrganizationProfileTab from "#routes/[handle]/settings/OrganizationProfileTab.svelte";
	import { installFetch } from "#storybook/installFetch.ts";

	const identity = { did: "did:plc:organization-tangled", handle: "tangled.org" } as const;
	const pds = "https://tranquil.example";
	const record: ProfileRecord = {
		$type: "org.tangled.actor.profile",
		isOrganization: true,
		description: "Social coding.",
		location: "Helsinki",
		links: ["https://tangled.org/"]
	};

	const { Story } = defineMeta({
		title: "Settings/OrganizationProfileTab",
		component: OrganizationProfileTab,
		args: { identity, profile: null },
		parameters: { auth: true },
		beforeEach: () =>
			installFetch((url) =>
				url.pathname === "/xrpc/blue.microcosm.identity.resolveMiniDoc"
					? Response.json({ ...identity, pds })
					: undefined
			)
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
		await expect(canvas.queryByRole("link", { name: "Change" })).not.toBeInTheDocument();
		await expect(
			canvas.queryByRole("button", { name: "Delete organization" })
		).not.toBeInTheDocument();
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
	name="Owner can change the handle"
	args={{ identity, profile: null, owner: true }}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("link", { name: "Change" })).toHaveAttribute(
			"href",
			`/${identity.handle}?tab=settings&section=handle`
		);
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
