<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import MembersTab from "$routes/[handle]/settings/members/MembersTab.svelte";
	import { organizationMembers } from "$lib/components/profile/organization/mock";

	const { Story } = defineMeta({
		title: "Settings/MembersTab",
		component: MembersTab,
		parameters: { sveltekit: { state: { page: { params: { handle: "tangled.org" } } } } }
	});
</script>

<Story
	name="Search members"
	play={async ({ canvas, userEvent }) => {
		const search = canvas.getByRole("searchbox", { name: "Search members" });
		await expect(canvas.getAllByRole("button", { name: /^More actions for / })).toHaveLength(
			organizationMembers.length
		);
		await expect(canvas.getByRole("link", { name: "Add member" })).toHaveAttribute(
			"href",
			"/tangled.org/settings/members/new"
		);
		await userEvent.type(search, "  UsEr.TLD  ");
		await expect(canvas.getByRole("link", { name: "user.tld" })).toBeVisible();
		await expect(canvas.getAllByRole("button", { name: /^More actions for / })).toHaveLength(1);
		await userEvent.clear(search);
		await userEvent.type(search, "no-such-member");
		await expect(canvas.getByText("No member matches your search")).toBeVisible();
		await expect(
			canvas.queryByRole("button", { name: /^More actions for / })
		).not.toBeInTheDocument();
		await userEvent.clear(search);
		await expect(canvas.queryByText("No member matches your search")).not.toBeInTheDocument();
		for (const member of organizationMembers) {
			await expect(canvas.getByRole("link", { name: member.handle })).toBeVisible();
		}
	}}
/>
