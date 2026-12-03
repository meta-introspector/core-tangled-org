<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import TimelineStarEvent from "#lib/components/timeline/TimelineStarEvent.svelte";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import type { StarEvent } from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";
	import type * as OrgTangledActorDefs from "#lib/api/lexicons/types/org/tangled/actor/defs.ts";
	import { alice, tangled as owner } from "#fixtures/identities.ts";

	const actor = alice as OrgTangledActorDefs.ProfileViewBasic;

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

	const moreItems = [...items, star("knot", "The git server that hosts repositories.", 3)];

	const { Story } = defineMeta({
		title: "Timeline/TimelineStarEvent",
		component: TimelineStarEvent,
		tags: ["autodocs"],
		args: { actor, items: items.slice(0, 1) }
	});
</script>

<Story name="Default" args={{ signedIn: true }} parameters={{ auth: true }} />

<Story
	name="Many stars"
	args={{ items }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("4 repositories")).toBeInTheDocument();
		await expect(canvas.queryByRole("button", { name: "Show all" })).toBeNull();
	}}
/>

<Story
	name="Collapsed stars"
	args={{ items: moreItems }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("Showing 3 of 5 repositories")).toBeInTheDocument();
		await expect(canvas.queryByText("tangled.org/bobbin")).toBeNull();
		await userEvent.click(canvas.getByRole("button", { name: "Show all", expanded: false }));
		await expect(canvas.getByText("tangled.org/knot")).toBeInTheDocument();
	}}
/>
