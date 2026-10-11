<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import TimelineFollowEvent from "$lib/components/timeline/TimelineFollowEvent.svelte";
	import type { TimelineEvent } from "$lib/components/timeline/group";
	import type { FollowEvent } from "$lib/api/lexicons/types/sh/tangled/feed/getTimeline";

	const actor = { did: "did:plc:oky5czdrnfjpqslsw2a5iclo", handle: "alice.tngl.sh" } as const;

	const follow = (
		handle: string,
		followersCount: number,
		followsCount: number
	): TimelineEvent<FollowEvent> =>
		({
			event: {
				$type: "sh.tangled.feed.getTimeline#followEvent",
				cid: "bafyreib2",
				uri: `at://${actor.did}/org.tangled.graph.follow/${handle}`,
				actor,
				subject: {
					did: `did:plc:${handle.replace(/\W/g, "")}`,
					handle,
					followersCount,
					followsCount
				}
			},
			eventAt: "2025-06-02T09:00:00Z"
		}) as TimelineEvent<FollowEvent>;

	const items = [
		follow("joshka.net", 128, 87),
		follow("mk.gg", 3, 0),
		follow("erlend.sh", 26, 10),
		follow("roomy.space", 4, 0),
		follow("oppi.li", 212, 64),
		follow("anirudh.fi", 301, 120),
		follow("boltless.me", 45, 30)
	];

	const { Story } = defineMeta({
		title: "Timeline/TimelineFollowEvent",
		component: TimelineFollowEvent,
		tags: ["autodocs"],
		args: { actor, items: items.slice(0, 1) }
	});
</script>

<Story name="Default" parameters={{ auth: true }}>
	{#snippet template(args)}
		<TimelineFollowEvent {...args} />
	{/snippet}
</Story>

<Story
	name="Two follows"
	args={{ items: items.slice(0, 2) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("2 users")).toBeInTheDocument();
		await expect(canvas.queryByRole("button", { name: /more/ })).toBeNull();
	}}
/>

<Story
	name="Three follows"
	args={{ items: items.slice(0, 3) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("3 users")).toBeInTheDocument();
		await expect(canvas.queryByRole("button", { name: /more/ })).toBeNull();
	}}
/>

<Story
	name="Collapsed"
	args={{ items }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("7 users")).toBeInTheDocument();
		await expect(canvas.queryByText("roomy.space")).toBeNull();
		await userEvent.click(canvas.getByRole("button", { name: "Show 4 more users" }));
		await expect(canvas.getByText("boltless.me")).toBeInTheDocument();
		await expect(canvas.queryByRole("button", { name: /more/ })).toBeNull();
	}}
/>
