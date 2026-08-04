<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullActions from "./PullActions.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullActions",
		component: PullActions,
		tags: ["autodocs"],
		args: {
			roundIdx: 1,
			latest: true,
			subjectUri: "at://did:plc:bob/sh.tangled.pull/123",
			markup: { repo: "tangled.org/core", ref: "master" }
		}
	});
</script>

<Story name="Latest" />
<Story name="Older" args={{ roundIdx: 0, latest: false }} />
