<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import ReportMenu from "./ReportMenu.svelte";

	const { Story } = defineMeta({
		title: "Moderation/ReportMenu",
		component: ReportMenu,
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

<Story name="Default" />

<!-- one popover opening another: the dialog has to survive the click that picked the item -->
<Story
	name="Opens the dialog"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /more actions/i }));
		await userEvent.click(canvas.getByRole("menuitem", { name: /report comment/i }));
		const dialog = await waitFor(() => {
			const el = canvas.getByRole("dialog", { hidden: true });
			expect(el).toBeVisible();
			return el;
		});
		await expect(within(dialog).getByText(/report this comment/i)).toBeVisible();
		await expect(within(dialog).getByLabelText(/reason/i)).toBeVisible();
	}}
/>

<!-- the noun names the reported thing, on the menu item and in the dialog title -->
<Story name="Reply" args={{ subjectNoun: "reply" }} />

<Story
	name="Issue"
	args={{
		subjectNoun: "issue",
		subjectUri: "at://did:plc:bob/sh.tangled.repo.issue/99"
	}}
/>

<Story
	name="Pull request"
	args={{
		subjectNoun: "pull request",
		subjectUri: "at://did:plc:bob/sh.tangled.repo.pull/99"
	}}
/>

<!-- no labelerDid prop: the moderation service comes from the site config -->
<Story
	name="Labeler from site config"
	args={{ labelerDid: undefined, subjectNoun: "issue" }}
	parameters={{
		sveltekit_experimental: {
			state: { page: { data: { publicConfig: { moderationServiceDid: "did:plc:labeler" } } } }
		}
	}}
/>

<Story name="No record ref" args={{ subjectCid: undefined }} />

<Story name="Own comment" args={{ authorDid: "did:plc:alice" }} />

<Story name="No labeler" args={{ labelerDid: "" }} />
