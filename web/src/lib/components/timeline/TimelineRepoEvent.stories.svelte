<script module lang="ts">
	import type { Did, Handle } from "@atcute/lexicons";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import TimelineRepoEvent from "#lib/components/timeline/TimelineRepoEvent.svelte";
	import type { TimelineEvent } from "#lib/components/timeline/group.ts";
	import type { RepoEvent } from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

	const owner = { did: "did:plc:3p7ejjxnufohsygt5vbyxb2i", handle: "tangled.org" } as const;
	const upstream = { did: "did:plc:oky5czdrnfjpqslsw2a5iclo", handle: "alice.tngl.sh" } as const;

	const repo = (slug: string, repoOwner: { did: Did; handle: Handle } = owner) => ({
		did: repoOwner.did,
		slug,
		owner: repoOwner,
		createdAt: "2025-06-01T10:30:00Z",
		description: "The knot server, appview, and everything that makes tangled tick.",
		starCount: 42
	});

	const event = (slug: string, source?: string): TimelineEvent<RepoEvent> =>
		({
			event: {
				$type: "org.tangled.feed.getTimeline#repoEvent",
				cid: "bafyreib2",
				uri: `at://${owner.did}/sh.tangled.repo/${slug}`,
				repo: repo(slug),
				source: source ? repo(source, upstream) : undefined
			},
			eventAt: "2025-06-02T09:00:00Z"
		}) as TimelineEvent<RepoEvent>;

	const { Story } = defineMeta({
		title: "Timeline/TimelineRepoEvent",
		component: TimelineRepoEvent,
		tags: ["autodocs"],
		args: { actor: owner, items: [event("core")] }
	});
</script>

<Story name="Created" parameters={{ auth: true }}>
	{#snippet template(args)}
		<TimelineRepoEvent {...args} />
	{/snippet}
</Story>

<Story name="Created with a long name" parameters={{ auth: true }}>
	{#snippet template(args)}
		<TimelineRepoEvent
			{...args}
			items={[event("cool-stuff-indeed-mate-its-pretty-fantastic-to-know-that-this-works-")]}
		/>
	{/snippet}
</Story>

<Story name="Forked" parameters={{ auth: true }}>
	{#snippet template(args)}
		<TimelineRepoEvent {...args} items={[event("core-fork", "core")]} />
	{/snippet}
</Story>

<Story
	name="Created many"
	args={{ items: [event("core"), event("spindle"), event("bobbin")] }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("created")).toBeInTheDocument();
		await expect(canvas.getByText("3 repositories")).toBeInTheDocument();
	}}
/>

<Story
	name="Forked many"
	args={{ items: [event("core-fork", "core"), event("spindle-fork", "spindle")] }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText("forked")).toBeInTheDocument();
		await expect(canvas.getByText("2 repositories")).toBeInTheDocument();
	}}
/>
