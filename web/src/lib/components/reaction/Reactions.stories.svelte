<script module lang="ts">
	import { PDS } from "#lib/api/cob.ts";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import {
		chip,
		chipCount,
		reactionWrite as respond,
		reactionCid as subjectCid,
		reactionSubjectUri as subjectUri,
		thumbsUp
	} from "#fixtures/reactions.ts";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
	import type { PlayContext } from "#storybook/play.ts";
	import { hang } from "#storybook/respond.ts";
	import Reactions from "#lib/components/reaction/Reactions.svelte";
	import ReactorList from "#lib/components/reaction/ReactorList.svelte";
	import {
		ORDERED_REACTION_KINDS,
		type ReactionGroup,
		type Reactor
	} from "#lib/components/reaction/reactions.ts";
	import Modal from "#lib/components/ui/Modal.svelte";

	const { Story } = defineMeta({
		title: "Reaction/Reactions",
		component: Reactions,
		tags: ["autodocs"]
	});

	const reactions: ReactionGroup[] = [
		thumbsUp,
		{
			kind: "❤️",
			count: 1,
			users: [{ did: "did:plc:erin", handle: "erin.tngl.sh" }],
			isReacted: false
		}
	];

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

	const longHandles = [
		"bartholomew-fitzgerald.northwind-industries-holdings.example.com",
		"aleksandra-wisniewska-kowalczyk.bsky.social",
		"jo.tngl.sh",
		"handle.invalid",
		"nguyễn-thị-minh-khai.example.vn"
	] as const;

	const worstCase: ReactionGroup[] = ORDERED_REACTION_KINDS.map((kind, k): ReactionGroup => {
		const others = Array.from({ length: k === 0 ? 92 - 7 : 1 }, (_, i): Reactor => ({
			did: `did:plc:${kind.codePointAt(0)}x${i}`,
			handle: longHandles[(i + k) % longHandles.length]
		}));
		const users: Reactor[] = [{ did: "did:plc:alice", handle: "alice.tngl.sh" }, ...others];
		return {
			kind,
			count: users.length,
			users,
			isReacted: true,
			viewerReaction: { ...mine, uri: `${mine.uri}${k}` }
		};
	});

	const oneReaction: ReactionGroup[] = [
		{
			kind: "👀",
			count: 1,
			users: [{ did: "did:plc:alice", handle: "alice.tngl.sh" }],
			isReacted: true,
			viewerReaction: mine
		}
	];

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
	<Reactions target={PDS} {reactions} {subjectUri} />
</Story>

<Story name="Signed in" parameters={{ auth: true }} asChild>
	<Reactions target={PDS} {reactions} {subjectUri} />
</Story>

<Story name="Summary" parameters={{ auth: true }} asChild>
	<Reactions target={PDS} reactions={withMine} {subjectUri} summarize="always" />
</Story>

<Story name="Summary with one reaction" parameters={{ auth: true }} asChild>
	<Reactions target={PDS} reactions={oneReaction} {subjectUri} summarize="always" />
</Story>

<Story name="Summary with every kind and long handles" parameters={{ auth: true }} asChild>
	<Reactions target={PDS} reactions={worstCase} {subjectUri} summarize="always" />
</Story>

<Story name="Summary right to left" parameters={{ auth: true }} asChild>
	<div dir="rtl">
		<Reactions target={PDS} reactions={withMine} {subjectUri} summarize="always" />
	</div>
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
	<Reactions target={PDS} {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Picking from the picker shows at once"
	parameters={{ auth: { respond: hang } }}
	play={pickerReacts}
	asChild
>
	<Reactions target={PDS} {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Picker reaction failed"
	parameters={{ auth: true }}
	beforeEach={holdErrorReset}
	play={pickerFails}
	asChild
>
	<Reactions target={PDS} {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Reacting from a chip shows at once"
	parameters={{ auth: { respond: hang } }}
	play={chipReacts}
	asChild
>
	<Reactions target={PDS} {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Unreacting from a chip shows at once"
	parameters={{ auth: { respond: hang } }}
	play={chipUnreacts}
	asChild
>
	<Reactions target={PDS} reactions={withMine} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Reacting twice from a chip"
	parameters={{ auth: { respond } }}
	play={chipTogglesTwice}
	asChild
>
	<Reactions target={PDS} {reactions} {subjectUri} {subjectCid} />
</Story>

<Story
	name="Chip reaction failed"
	parameters={{ auth: true }}
	beforeEach={holdErrorReset}
	play={chipFails}
	asChild
>
	<Reactions target={PDS} {reactions} {subjectUri} {subjectCid} />
</Story>

<!-- the parent hands back what bobbin had before the write landed -->
<Story
	name="A stale re-read keeps the clicked reaction"
	parameters={{ auth: { respond } }}
	play={staleRead}
	asChild
>
	<Reactions target={PDS} reactions={read} {subjectUri} {subjectCid} />
	<button onclick={() => (read = [...reactions])}>Re-read</button>
</Story>

<Story
	name="A held reaction does not follow a new subject"
	parameters={{ auth: { respond } }}
	play={subjectMoves}
	asChild
>
	<Reactions
		target={PDS}
		{reactions}
		subjectUri={otherSubject ? `${subjectUri}2` : subjectUri}
		{subjectCid}
	/>
	<button onclick={() => (otherSubject = true)}>Next issue</button>
</Story>
