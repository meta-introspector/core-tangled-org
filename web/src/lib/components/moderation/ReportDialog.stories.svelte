<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import ReportDialog from "./ReportDialog.svelte";

	const { Story } = defineMeta({
		title: "Moderation/ReportDialog",
		component: ReportDialog,
		tags: ["autodocs"],
		parameters: { auth: true },
		args: {
			open: true,
			labelerDid: "did:plc:labeler",
			subjectLabel: "this comment",
			subject: {
				kind: "record" as const,
				uri: "at://did:plc:bob/sh.tangled.feed.comment/aaa",
				cid: "bafyreidfayvfuwqa7qlnopdjiqrxzs6blmoeu4rujcjtnci5beludirz2a"
			}
		}
	});
</script>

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
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.selectOptions(canvas.getByLabelText(/reason/i), [
			"tools.ozone.report.defs#reasonMisleadingSpam"
		]);
		await userEvent.click(canvas.getByRole("button", { name: /^report$/i }));
		await waitFor(() =>
			expect(canvas.getByRole("alert")).toHaveTextContent(/network request failed/i)
		);
	}}
/>
