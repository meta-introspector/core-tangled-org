<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Reactions from "#lib/components/reaction/Reactions.svelte";
	import ReactorList from "#lib/components/reaction/ReactorList.svelte";
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";
	import Modal from "#lib/components/ui/Modal.svelte";

	const { Story } = defineMeta({
		title: "Reaction/Reactions",
		component: Reactions,
		tags: ["autodocs"]
	});

	const subjectUri = "at://did:plc:example/sh.tangled.repo.issue/3kabc";

	const reactions: ReactionGroup[] = [
		{
			kind: "👍",
			count: 3,
			users: [
				{ did: "did:plc:bob", handle: "bob.tngl.sh" },
				{ did: "did:plc:charlie", handle: "charlie.tngl.sh" },
				{ did: "did:plc:david", handle: "david.tngl.sh" }
			],
			isReacted: false
		},
		{
			kind: "❤️",
			count: 1,
			users: [{ did: "did:plc:erin", handle: "erin.tngl.sh" }],
			isReacted: false
		}
	];
</script>

<Story name="Signed out" parameters={{ auth: false }} asChild>
	<Reactions {reactions} {subjectUri} />
</Story>

<Story name="Signed in" parameters={{ auth: true }} asChild>
	<Reactions {reactions} {subjectUri} />
</Story>

<Story name="Reactor drawer" asChild>
	<Modal open drawer title="Reactions">
		<ReactorList {reactions} />
	</Modal>
</Story>
