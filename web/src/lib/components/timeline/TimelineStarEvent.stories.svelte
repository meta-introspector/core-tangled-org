<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import TimelineStarEvent from "#lib/components/timeline/TimelineStarEvent.svelte";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import type { StarEvent } from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

	const owner = { did: "did:plc:3p7ejjxnufohsygt5vbyxb2i", handle: "tangled.org" };
	const actor = { did: "did:plc:oky5czdrnfjpqslsw2a5iclo", handle: "alice.tngl.sh" } as const;

	const star = (slug: string, description: string, starCount: number): TimelineEvent<StarEvent> =>
		({
			event: {
				$type: "org.tangled.feed.getTimeline#starEvent",
				cid: "bafyreib2",
				uri: `at://${actor.did}/org.tangled.feed.star/${slug}`,
				actor,
				repo: {
					did: owner.did,
					slug,
					owner,
					createdAt: "2025-06-01T10:30:00Z",
					description,
					starCount
				}
			},
			eventAt: "2025-06-02T09:00:00Z"
		}) as TimelineEvent<StarEvent>;

	const items = [
		star("core", "The knot server, appview, and everything that makes tangled tick.", 42),
		star("spindle", "A tiny CI runner that speaks the pipeline lexicon.", 17),
		star("lexicons", "The sh.tangled lexicon definitions.", 9),
		star("bobbin", "The API server behind the web frontend.", 5)
	];

	const { Story } = defineMeta({
		title: "Timeline/TimelineStarEvent",
		component: TimelineStarEvent,
		tags: ["autodocs"],
		args: { actor, items: items.slice(0, 1) }
	});
</script>

<Story name="Default" parameters={{ auth: true }}>
	{#snippet template(args)}
		<TimelineStarEvent {...args} />
	{/snippet}
</Story>

<Story
	name="Collapsed"
	args={{ items }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("4 repositories")).toBeInTheDocument();
		await userEvent.click(canvas.getByRole("button", { name: "Show 1 more repository" }));
		await expect(canvas.queryByRole("button", { name: /more/ })).toBeNull();
	}}
/>
