<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import MembersTab from "$routes/[handle]/settings/members/MembersTab.svelte";

	const { Story } = defineMeta({
		title: "Settings/MembersTab",
		component: MembersTab,
		args: { handle: "tangled.org", did: "did:plc:organization-tangled" },
		parameters: { auth: false }
	});
</script>

<Story
	name="Signed out"
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("heading", { name: "Members" })).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Add member" })).toHaveAttribute(
			"href",
			"/tangled.org?tab=settings&section=invite"
		);
		await expect(await canvas.findByText("No members yet")).toBeVisible();
	}}
/>
