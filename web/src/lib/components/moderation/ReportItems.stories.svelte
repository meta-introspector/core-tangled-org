<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { expect, screen, userEvent, waitFor, within } from "storybook/test";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";

	const { Story } = defineMeta({
		title: "Moderation/ReportItems",
		component: ReportItems,
		tags: ["autodocs"],
		parameters: { auth: true },
		args: {
			labelerDid: "did:plc:labeler",
			subjectUri: "at://did:plc:bob/sh.tangled.feed.comment/aaa",
			subjectCid: "bafyreidfayvfuwqa7qlnopdjiqrxzs6blmoeu4rujcjtnci5beludirz2a",
			authorDid: "did:plc:bob",
			authorHandle: "bob.pds.tngl.boltless.dev"
		}
	});
</script>

{#snippet template(args: ComponentProps<typeof ReportItems>)}
	<MoreMenu label="More actions for @bob.pds.tngl.boltless.dev">
		<ReportItems {...args} />
	</MoreMenu>
{/snippet}

<Story name="Default" {template} />

<Story
	name="Opens the dialog"
	{template}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /more actions/i }));
		await userEvent.click(canvas.getByRole("menuitem", { name: /report comment/i }));
		const dialog = await waitFor(() => {
			const el = screen.getByRole("dialog", { hidden: true });
			expect(el).toBeVisible();
			return el;
		});
		await expect(within(dialog).getByText(/report this comment/i)).toBeVisible();
		await expect(within(dialog).getByLabelText(/reason/i)).toBeVisible();
	}}
/>

<Story name="Reply" {template} args={{ subjectNoun: "reply" }} />

<Story
	name="Issue"
	{template}
	args={{
		subjectNoun: "issue",
		subjectUri: "at://did:plc:bob/sh.tangled.repo.issue/99"
	}}
/>

<Story
	name="Pull request"
	{template}
	args={{
		subjectNoun: "pull request",
		subjectUri: "at://did:plc:bob/sh.tangled.repo.pull/99"
	}}
/>

<Story
	name="Labeler from site config"
	{template}
	args={{ labelerDid: undefined, subjectNoun: "issue" }}
	parameters={{
		sveltekit_experimental: {
			state: { page: { data: { publicConfig: { moderationServiceDid: "did:plc:labeler" } } } }
		}
	}}
/>

<Story name="Account only" {template} args={{ subjectUri: undefined, subjectCid: undefined }} />

<Story name="Own comment" {template} args={{ authorDid: "did:plc:alice" }} />

<Story name="No labeler" {template} args={{ labelerDid: "" }} />
