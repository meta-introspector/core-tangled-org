<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Reactions from "$lib/components/reaction/Reactions.svelte";
	import ReactorList from "$lib/components/reaction/ReactorList.svelte";
	import type { ReactionGroup } from "$lib/components/reaction/reactions";
	import Modal from "$lib/components/ui/Modal.svelte";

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
				{ did: "did:plc:eti", handle: "eti.tf" },
				{ did: "did:plc:anirudh", handle: "anirudh.fi" },
				{ did: "did:plc:oppi", handle: "oppi.li" }
			],
			isReacted: false
		},
		{
			kind: "❤️",
			count: 1,
			users: [{ did: "did:plc:ptr", handle: "ptr.pet" }],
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
