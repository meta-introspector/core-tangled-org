<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CommitSignature from "$lib/components/repo/CommitSignature.svelte";

	const { Story } = defineMeta({
		title: "Repo/CommitSignature",
		component: CommitSignature,
		tags: ["autodocs"],
		args: {
			hash: "9a925efef6a0e6dfcd2d4317b4a1eee8752928b8",
			fingerprint: "SHA256:5d1f0a3c9b8e47d2a1c6f4e8b3d7a2c5e9f1b6d8a0c2e4f6a8b0c2d4e6f8a0b",
			committerHandle: "alice.tngl.sh",
			committerDid: "did:plc:alice"
		}
	});
</script>

<Story name="Verified" />
<Story
	name="WithLink"
	args={{ href: "/alice/tangled/commit/9a925efef6a0e6dfcd2d4317b4a1eee8752928b8" }}
/>
<Story name="LongFingerprint" args={{ fingerprint: `SHA256:${"a".repeat(43)}` }} />
<Story name="AnonymousCommitter" args={{ committerHandle: "", committerDid: "" }} />
