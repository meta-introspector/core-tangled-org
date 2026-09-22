<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import OrganizationProfileTab from "$routes/[handle]/settings/OrganizationProfileTab.svelte";

	const { Story } = defineMeta({
		title: "Settings/OrganizationProfileTab",
		component: OrganizationProfileTab,
		parameters: { sveltekit: { state: { page: { params: { handle: "tangled.org" } } } } }
	});
</script>

<Story
	name="Profile"
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("heading", { name: "Profile" })).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Change avatar" })).toHaveAttribute(
			"href",
			expect.stringContaining("?tab=settings&section=avatar")
		);
		await expect(canvas.getByRole("textbox", { name: "Description" })).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Delete organization" })).toBeVisible();
		for (const removed of ["Pronouns", "Vanity stats", "Interface", "Theme"]) {
			await expect(canvas.queryByText(removed)).not.toBeInTheDocument();
		}
	}}
/>
