<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { expect, screen, waitFor, within } from "storybook/test";
	import { reportedComment } from "#fixtures/comments.ts";
	import { moderationPage } from "#storybook/moderation.ts";
	import type { PlayContext } from "#storybook/play.ts";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import ReportItems from "#lib/components/moderation/ReportItems.svelte";

	const openMenu = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		await userEvent.click(canvas.getByRole("button", { name: /more actions/i }));
	};

	const { Story } = defineMeta({
		title: "Moderation/ReportItems",
		component: ReportItems,
		tags: ["autodocs"],
		render: template,
		play: openMenu,
		parameters: { auth: true },
		args: {
			labelerDid: "did:plc:labeler",
			subjectUri: reportedComment.uri,
			subjectCid: reportedComment.cid,
			subjectPrivate: false,
			authorDid: "did:plc:bob",
			authorHandle: "bob.tngl.sh"
		}
	});
</script>

{#snippet template(args: ComponentProps<typeof ReportItems>)}
	<MoreMenu label="More actions for @bob.tngl.sh">
		<ReportItems {...args} />
	</MoreMenu>
{/snippet}

<Story name="Default" />

<Story
	name="Opens the dialog"
	play={async (context) => {
		await openMenu(context);
		const { canvas, userEvent } = context;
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

<Story
	name="Labeler from site config"
	args={{ labelerDid: undefined, subjectNoun: "issue" }}
	parameters={moderationPage}
/>

<Story name="Account only" args={{ subjectUri: undefined, subjectCid: undefined }} />

<Story name="Own comment" args={{ authorDid: "did:plc:alice" }} />

<Story name="No labeler" args={{ labelerDid: "" }} />
