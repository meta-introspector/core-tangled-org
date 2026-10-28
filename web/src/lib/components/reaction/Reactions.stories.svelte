<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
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
	const subjectCid = "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e";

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

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const respond = (): Response =>
		Response.json({
			uri: "at://did:plc:alice/org.tangled.feed.reaction/3lknew",
			cid: subjectCid
		});

	const menuOpen = (canvas: PlayContext["canvas"]) =>
		canvas.getByRole("menu", { hidden: true }).matches(":popover-open");

	const pickerCloses = async ({ canvas }: PlayContext) => {
		await userEvent.click(await canvas.findByRole("button", { name: "React" }));
		await waitFor(() => expect(menuOpen(canvas)).toBe(true));
		await userEvent.click(await canvas.findByRole("button", { name: "React with 🎉" }));
		await waitFor(() => expect(menuOpen(canvas)).toBe(false));
	};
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

<Story
	name="Picking from the picker closes it"
	parameters={{ auth: { respond } }}
	play={pickerCloses}
	asChild
>
	<Reactions {reactions} {subjectUri} {subjectCid} />
</Story>
