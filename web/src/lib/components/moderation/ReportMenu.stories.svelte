<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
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

<Story name="No record ref" args={{ subjectCid: undefined }} />

<Story name="Own comment" args={{ authorDid: "did:plc:alice" }} />

<Story name="No labeler" args={{ labelerDid: "" }} />
