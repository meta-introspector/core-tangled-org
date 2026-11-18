<script module lang="ts">
	import { PDS } from "#lib/api/cob.ts";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import { reactionSubjectUri } from "#fixtures/reactions.ts";
	import ReactionPicker from "#lib/components/reaction/ReactionPicker.svelte";
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";

	const { Story } = defineMeta({
		title: "Reaction/ReactionPicker",
		component: ReactionPicker,
		tags: ["autodocs"],
		args: { subjectUri: reactionSubjectUri, groups: [], onchange: fn(), target: PDS }
	});

	const reacted = (kind: ReactionGroup["kind"], rkey: string): ReactionGroup => ({
		kind,
		count: 1,
		users: [{ did: "did:plc:example", handle: "example.tngl.sh" }],
		isReacted: true,
		viewerReaction: { uri: `at://did:plc:example/sh.tangled.feed.reaction/${rkey}` }
	});
</script>

<Story name="Default" />

<Story
	name="With existing reactions"
	args={{ groups: [reacted("👍", "3karkey1"), reacted("🎉", "3karkey2")] }}
/>
