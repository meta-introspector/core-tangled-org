<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ReactionPicker from "#lib/components/reaction/ReactionPicker.svelte";
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";

	const { Story } = defineMeta({
		title: "Reaction/ReactionPicker",
		component: ReactionPicker,
		tags: ["autodocs"]
	});

	const subjectUri = "at://did:plc:example/sh.tangled.repo.issue/3kabc";

	const reacted = (kind: ReactionGroup["kind"], rkey: string): ReactionGroup => ({
		kind,
		count: 1,
		users: [{ did: "did:plc:example", handle: "example.tngl.sh" }],
		isReacted: true,
		viewerReaction: { uri: `at://did:plc:example/sh.tangled.feed.reaction/${rkey}` }
	});
</script>

<Story name="Default" asChild>
	<ReactionPicker {subjectUri} groups={[]} onchange={(next) => console.log("changed", next)} />
</Story>

<Story name="With existing reactions" asChild>
	<ReactionPicker
		{subjectUri}
		groups={[reacted("👍", "3karkey1"), reacted("🎉", "3karkey2")]}
		onchange={(next) => console.log("changed", next)}
	/>
</Story>
