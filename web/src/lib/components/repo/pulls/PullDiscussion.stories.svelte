<script module lang="ts">
	import { rawHref } from "$lib/routes";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { sampleComments } from "$lib/components/comment/sampleComments";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import PullDiscussion from "./PullDiscussion.svelte";
	import type { ComponentProps } from "svelte";

	type Args = ComponentProps<typeof PullDiscussion>;

	// the same two versions the pull page's loader fixtures describe
	const versions = [
		{
			base: "01117fdd",
			head: "f3c356fc",
			createdAt: "2026-07-28T10:12:00Z",
			comments: [sampleComments.byjp, sampleComments.cam, sampleComments.samuel]
		},
		{
			base: "01117fdd",
			head: "9a925efe",
			createdAt: "2026-08-04T16:40:00Z",
			comments: [sampleComments.knowtheory, sampleComments.mine]
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullDiscussion",
		component: PullDiscussion,
		tags: ["autodocs"],
		argTypes: {
			state: {
				control: { type: "inline-radio" },
				options: ["open", "merged", "closed"]
			}
		},
		args: {
			state: "open" as const,
			versions,
			authorHandle: "bob.pds.tngl.boltless.dev",
			authorDid: "did:plc:bob",
			subjectUri: "at://did:plc:bob/sh.tangled.pull/123",
			activeVersion: 1,
			versionHref: (v: number) => rawHref(`/tangled.org/core/pulls/at%3A%2F%2Fpull/${v}`),
			markup: { repo: "tangled.org/core", ref: "master" }
		}
	});
</script>

<!-- on the real page the discussion column is `sticky` inside a 25vw column. this
     wrapper takes that place, so the round cards do not stretch to the full width of
     the docs page -->
{#snippet rail(args: Args)}
	<div class="w-md max-w-full">
		<MockAuthProvider>
			<PullDiscussion {...args} />
		</MockAuthProvider>
	</div>
{/snippet}

<Story name="Open">
	{#snippet template(args)}{@render rail(args)}{/snippet}
</Story>

<Story name="Merged" args={{ state: "merged" }}>
	{#snippet template(args)}{@render rail(args)}{/snippet}
</Story>

<Story name="Closed" args={{ state: "closed" }}>
	{#snippet template(args)}{@render rail(args)}{/snippet}
</Story>

<!-- on the older round the Diff button disappears, but the newest round keeps its own -->
<Story name="Older round active" args={{ activeVersion: 0 }}>
	{#snippet template(args)}{@render rail(args)}{/snippet}
</Story>

<!-- signed out: the action strip disappears completely. in the appview the
     `action-card-N` element becomes `hidden` without a LoggedInUser -->
<Story name="Logged out">
	{#snippet template(args)}
		<div class="w-md max-w-full"><PullDiscussion {...args} /></div>
	{/snippet}
</Story>
