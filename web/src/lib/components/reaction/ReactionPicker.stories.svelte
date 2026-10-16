<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ReactionPicker from "#lib/components/reaction/ReactionPicker.svelte";

	const { Story } = defineMeta({
		title: "Reaction/ReactionPicker",
		component: ReactionPicker,
		tags: ["autodocs"]
	});

	const subjectUri = "at://did:plc:example/sh.tangled.repo.issue/3kabc";
</script>

<Story name="Default" asChild>
	<ReactionPicker
		{subjectUri}
		onreacted={(kind, mine) => console.log("reacted", kind, mine.uri)}
	/>
</Story>

<Story name="With existing reactions" asChild>
	<ReactionPicker
		{subjectUri}
		reacted={new Map([
			["👍", { uri: "at://did:plc:example/sh.tangled.feed.reaction/3karkey1" }],
			["🎉", { uri: "at://did:plc:example/sh.tangled.feed.reaction/3karkey2" }]
		])}
	/>
</Story>
