<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import TimelineFollowEvent from "#lib/components/timeline/TimelineFollowEvent.svelte";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import type { FollowEvent } from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";
	import type * as OrgTangledActorDefs from "#lib/api/lexicons/types/org/tangled/actor/defs.ts";
	import { alice } from "#fixtures/identities.ts";

	const actor = alice as OrgTangledActorDefs.ProfileViewBasic;

	const follow = (
		handle: string,
		followersCount: number,
		followsCount: number
	): TimelineEvent<FollowEvent> =>
		({
			event: {
				$type: "org.tangled.feed.getTimeline#followEvent",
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
		follow("erin.tngl.sh", 128, 87),
		follow("frank.tngl.sh", 3, 0),
		follow("grace.tngl.sh", 26, 10),
		follow("heidi.tngl.sh", 4, 0),
		follow("bob.tngl.sh", 212, 64),
		follow("charlie.tngl.sh", 301, 120),
		follow("david.tngl.sh", 45, 30)
	];

	const { Story } = defineMeta({
		title: "Timeline/TimelineFollowEvent",
		component: TimelineFollowEvent,
		tags: ["autodocs"],
		args: { actor, items: items.slice(0, 1) }
	});
</script>

<Story name="Default" args={{ signedIn: true }} parameters={{ auth: true }} />

<Story
	name="Two follows"
	args={{ items: items.slice(0, 2) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("2 users")).toBeInTheDocument();
		await expect(canvas.queryByRole("button", { name: "Show all" })).toBeNull();
	}}
/>

<Story
	name="Three follows"
	args={{ items: items.slice(0, 3) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("3 users")).toBeInTheDocument();
		await expect(canvas.queryByRole("button", { name: "Show all" })).toBeNull();
	}}
/>

<Story
	name="Many follows"
	args={{ items }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("7 users")).toBeInTheDocument();
		await expect(canvas.queryByText("heidi.tngl.sh")).toBeNull();
		await expect(canvas.getByText("Showing 3 of 7 users")).toBeInTheDocument();
		await userEvent.click(canvas.getByRole("button", { name: "Show all", expanded: false }));
		await expect(canvas.getByText("david.tngl.sh")).toBeInTheDocument();
		await expect(canvas.getByText("Showing all 7 users")).toBeInTheDocument();
		await userEvent.click(canvas.getByRole("button", { name: "Show less", expanded: true }));
		await waitFor(() => expect(canvas.queryByText("heidi.tngl.sh")).toBeNull());
	}}
/>
