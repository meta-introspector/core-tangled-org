<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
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

	// the write never settles, so what the page shows is the optimistic state
	const hang = () => new Promise<Response>(() => {});

	const respond = (pathname: string): Response =>
		pathname.includes("putRecord")
			? Response.json({
					uri: "at://did:plc:alice/org.tangled.feed.reaction/3lknew",
					cid: subjectCid
				})
			: Response.json({});

	const mine = {
		uri: "at://did:plc:alice/org.tangled.feed.reaction/3lkmine",
		cid: subjectCid
	};

	const withMine: ReactionGroup[] = [
		{
			...reactions[0],
			count: 4,
			users: [...reactions[0].users, { did: "did:plc:alice", handle: "alice.tngl.sh" }],
			isReacted: true,
			viewerReaction: mine
		},
		reactions[1]
	];

	const chip = (canvas: PlayContext["canvas"], kind: string) =>
		canvas.getByRole("button", { name: new RegExp(`^${kind}`) });

	const chipCount = (canvas: PlayContext["canvas"], kind: string, count: number) =>
		waitFor(() => expect(chip(canvas, kind)).toHaveAttribute("data-count", String(count)));

	const chipReacts = async ({ canvas }: PlayContext) => {
		await userEvent.click(await canvas.findByRole("button", { name: /^👍/ }));
		await chipCount(canvas, "👍", 4);
		await expect(chip(canvas, "👍")).toHaveAttribute("aria-pressed", "true");
	};

	const chipUnreacts = async ({ canvas }: PlayContext) => {
		await userEvent.click(await canvas.findByRole("button", { name: /^👍/ }));
		await chipCount(canvas, "👍", 3);
		await expect(chip(canvas, "👍")).toHaveAttribute("aria-pressed", "false");
	};

	const chipTogglesTwice = async (context: PlayContext) => {
		await chipReacts(context);
		await waitFor(() => expect(chip(context.canvas, "👍")).toBeEnabled());
		await userEvent.click(chip(context.canvas, "👍"));
		await chipCount(context.canvas, "👍", 3);
	};

	const chipFails = async ({ canvas }: PlayContext) => {
		await userEvent.click(await canvas.findByRole("button", { name: /^👍/ }));
		await waitFor(() => expect(chip(canvas, "👍")).toHaveAttribute("data-variant", "danger"));
		await chipCount(canvas, "👍", 3);
		await userEvent.hover(chip(canvas, "👍"));
		await waitFor(() =>
			expect(screen.getByRole("tooltip")).toHaveTextContent("Something went wrong")
		);
	};

	const menuOpen = (canvas: PlayContext["canvas"]) =>
		canvas.getByRole("menu", { hidden: true }).matches(":popover-open");

	const pick = async (canvas: PlayContext["canvas"]) => {
		await userEvent.click(await canvas.findByRole("button", { name: "React" }));
		await waitFor(() => expect(menuOpen(canvas)).toBe(true));
		await userEvent.click(await canvas.findByRole("button", { name: "React with 🎉" }));
	};

	const pickerCloses = async ({ canvas }: PlayContext) => {
		await pick(canvas);
		await waitFor(() => expect(menuOpen(canvas)).toBe(false));
	};

	const pickerReacts = async ({ canvas }: PlayContext) => {
		await pick(canvas);
		await chipCount(canvas, "🎉", 1);
	};

	const staleRead = async ({ canvas }: PlayContext) => {
		await chipReacts({ canvas });
		await userEvent.click(canvas.getByRole("button", { name: "Re-read" }));
		await chipCount(canvas, "👍", 4);
	};

	const subjectMoves = async ({ canvas }: PlayContext) => {
		await chipReacts({ canvas });
		await userEvent.click(canvas.getByRole("button", { name: "Next issue" }));
		await chipCount(canvas, "👍", 3);
	};

	const pickerFails = async ({ canvas }: PlayContext) => {
		await pick(canvas);
		const trigger = canvas.getByRole("button", { name: "React" });
		await waitFor(() => expect(trigger).toHaveAttribute("data-variant", "danger"));
		await expect(canvas.queryByRole("button", { name: /^🎉/ })).toBeNull();
	};
</script>

<script lang="ts">
	let read = $state(reactions);
	let otherSubject = $state(false);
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
	parameters={{ auth: { respond: hang } }}
	play={pickerCloses}
	asChild
>
	<Reactions {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Picking from the picker shows at once"
	parameters={{ auth: { respond: hang } }}
	play={pickerReacts}
	asChild
>
	<Reactions {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Picker reaction failed"
	parameters={{ auth: true }}
	beforeEach={holdErrorReset}
	play={pickerFails}
	asChild
>
	<Reactions {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Reacting from a chip shows at once"
	parameters={{ auth: { respond: hang } }}
	play={chipReacts}
	asChild
>
	<Reactions {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Unreacting from a chip shows at once"
	parameters={{ auth: { respond: hang } }}
	play={chipUnreacts}
	asChild
>
	<Reactions reactions={withMine} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Reacting twice from a chip"
	parameters={{ auth: { respond } }}
	play={chipTogglesTwice}
	asChild
>
	<Reactions {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Chip reaction failed"
	parameters={{ auth: true }}
	beforeEach={holdErrorReset}
	play={chipFails}
	asChild
>
	<Reactions {reactions} {subjectUri} {subjectCid} />
</Story>

<!-- the parent hands back what bobbin had before the write landed -->
<Story
	name="A stale re-read keeps the clicked reaction"
	parameters={{ auth: { respond } }}
	play={staleRead}
	asChild
>
	<Reactions reactions={read} {subjectUri} {subjectCid} />
	<button onclick={() => (read = [...reactions])}>Re-read</button>
</Story>

<Story
	name="A held reaction does not follow a new subject"
	parameters={{ auth: { respond } }}
	play={subjectMoves}
	asChild
>
	<Reactions {reactions} subjectUri={otherSubject ? `${subjectUri}2` : subjectUri} {subjectCid} />
	<button onclick={() => (otherSubject = true)}>Next issue</button>
</Story>
