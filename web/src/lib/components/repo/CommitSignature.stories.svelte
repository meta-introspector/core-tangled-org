<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import CommitSignature from "#lib/components/repo/CommitSignature.svelte";
	import { signOffsFrom } from "#lib/api/repo.ts";
	import { worstCaseCommitter, worstCaseSignOffBody } from "#fixtures/commits.ts";

	const { Story } = defineMeta({
		title: "Repo/CommitSignature",
		component: CommitSignature,
		tags: ["autodocs"],
		args: {
			fingerprint: "SHA256:5d1f0a3c9b8e47d2a1c6f4e8b3d7a2c5e9f1b6d8a0c2e4f6a8b0c2d4e6f8a0b",
			committerHandle: "alice.tngl.sh",
			committerDid: "did:plc:alice"
		}
	});

	const signOffs = [
		{
			line: "Signed-off-by: alice <alice@tangled.org>",
			name: "alice",
			email: "alice@tangled.org"
		}
	];
</script>

<Story name="Verified" />
<Story name="Long fingerprint" args={{ fingerprint: `SHA256:${"a".repeat(43)}` }} />
<Story name="Anonymous committer" args={{ committerHandle: "", committerDid: "" }} />
<Story name="Verified and signed off" args={{ signOffs }} />
<Story name="Signed off only" args={{ fingerprint: undefined, signOffs }} />
<Story
	name="Worst case"
	args={{ ...worstCaseCommitter, signOffs: signOffsFrom(worstCaseSignOffBody) }}
/>
<Story
	name="Worst case, signed off only"
	args={{ fingerprint: undefined, signOffs: signOffsFrom(worstCaseSignOffBody) }}
/>
