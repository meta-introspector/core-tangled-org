<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import TimelineStargazers from "#lib/components/timeline/TimelineStargazers.svelte";
	import TimelineFollowers from "#lib/components/timeline/TimelineFollowers.svelte";
	import TimelineForkers from "#lib/components/timeline/TimelineForkers.svelte";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import type {
		FollowEvent,
		RepoEvent,
		StarEvent
	} from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

	const owner = { did: "did:plc:3p7ejjxnufohsygt5vbyxb2i", handle: "tangled.org" };
	const handles = [
		"alice.tngl.sh",
		"frank.tngl.sh",
		"grace.tngl.sh",
		"bob.tngl.sh",
		"charlie.tngl.sh"
	];
	const actors = handles.map((handle) => ({
		did: `did:plc:${handle.replace(/\W/g, "")}`,
		handle
	}));

	const repo = (repoOwner = owner, slug = "core") => ({
		did: repoOwner.did,
		slug,
		owner: repoOwner,
		createdAt: "2025-06-01T10:30:00Z",
		description: "The knot server, appview, and everything that makes tangled tick.",
		starCount: 1400
	});

	const stars = actors.map(
		(actor) =>
			({
				event: {
					$type: "org.tangled.feed.getTimeline#starEvent",
					cid: "bafyreib2",
					uri: `at://${actor.did}/org.tangled.feed.star/core`,
					actor,
					repo: repo()
				},
				eventAt: "2025-06-02T09:00:00Z"
			}) as TimelineEvent<StarEvent>
	);

	const follows = actors.map(
		(actor) =>
			({
				event: {
					$type: "org.tangled.feed.getTimeline#followEvent",
					cid: "bafyreib2",
					uri: `at://${actor.did}/org.tangled.graph.follow/tangled`,
					actor,
					subject: { ...owner, followersCount: 2400, followsCount: 12 }
				},
				eventAt: "2025-06-02T09:00:00Z"
			}) as TimelineEvent<FollowEvent>
	);

	const forks = actors.slice(0, 3).map(
		(actor) =>
			({
				event: {
					$type: "org.tangled.feed.getTimeline#repoEvent",
					cid: "bafyreib2",
					uri: `at://${actor.did}/sh.tangled.repo/core`,
					repo: repo(actor),
					source: repo()
				},
				eventAt: "2025-06-02T09:00:00Z"
			}) as TimelineEvent<RepoEvent>
	);

	const { Story } = defineMeta({
		title: "Timeline/TimelineTargets",
		tags: ["autodocs"]
	});
</script>

<Story
	name="Stargazers"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("5 users")).toBeInTheDocument();
		await expect(
			canvas.getAllByRole("link", {
				name: /alice\.tngl\.sh|frank\.tngl\.sh|grace\.tngl\.sh|bob\.tngl\.sh|charlie\.tngl\.sh/
			})
		).toHaveLength(5);
		await expect(canvas.queryByRole("button", { name: /more/ })).toBeNull();
	}}
>
	<TimelineStargazers items={stars} signedIn />
</Story>

<Story name="Followers" parameters={{ auth: true }}>
	<TimelineFollowers items={follows} signedIn />
</Story>

<Story
	name="Forkers"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("3 users")).toBeInTheDocument();
		await expect(canvas.queryByRole("button", { name: /more/ })).toBeNull();
	}}
>
	<TimelineForkers items={forks} signedIn />
</Story>
