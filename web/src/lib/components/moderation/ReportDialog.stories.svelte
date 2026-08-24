<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import ReportDialog from "./ReportDialog.svelte";

	const subject = {
		kind: "record" as const,
		uri: "at://did:plc:bob/sh.tangled.feed.comment/aaa",
		cid: "bafyreidfayvfuwqa7qlnopdjiqrxzs6blmoeu4rujcjtnci5beludirz2a"
	};

	const spam = "tools.ozone.report.defs#reasonMisleadingSpam";

	// the reason field is a Combobox: a trigger button over a listbox popover
	const pickReason = async () => {
		await userEvent.click(screen.getByLabelText(/reason/i));
		await userEvent.click(await screen.findByRole("option", { name: "Spam" }));
	};
	const details = "Posting the same link on every issue.";

	// what the labeler answers with once it accepted the report
	const reportAccepted = () =>
		Response.json({
			id: 4127,
			reasonType: spam,
			reason: details,
			subject: {
				$type: "com.atproto.repo.strongRef",
				uri: subject.uri,
				cid: subject.cid
			},
			reportedBy: "did:plc:alice",
			createdAt: "2026-08-21T09:12:00.000Z"
		});

	const { Story } = defineMeta({
		title: "Moderation/ReportDialog",
		component: ReportDialog,
		tags: ["autodocs"],
		parameters: { auth: true },
		args: {
			open: true,
			labelerDid: "did:plc:labeler",
			subjectLabel: "this comment",
			subject
		}
	});
</script>

<!-- Modal portals the dialog onto <body>, so the queries are document-wide, not canvas-scoped -->
<Story name="Record" />

<Story
	name="Account"
	args={{
		subject: { kind: "account", did: "did:plc:bob" },
		subjectLabel: "@bob.pds.tngl.boltless.dev"
	}}
/>

<Story
	name="Failed submission"
	play={async () => {
		await pickReason();
		await userEvent.click(screen.getByRole("button", { name: /^submit report$/i }));
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent(/network request failed/i)
		);
	}}
/>

<Story
	name="Report sent"
	parameters={{ auth: { respond: reportAccepted } }}
	play={async () => {
		await pickReason();
		await userEvent.type(screen.getByLabelText(/details/i), details);
		await userEvent.click(screen.getByRole("button", { name: /^submit report$/i }));
		await waitFor(() => expect(screen.getByText(/report sent/i)).toBeVisible());
		await expect(screen.getByRole("button", { name: /done/i })).toBeVisible();
		await expect(screen.queryByLabelText(/reason/i)).toBeNull();
	}}
/>
