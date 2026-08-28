<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import PullCommitListDiff from "./PullCommitListDiff.svelte";
	import { pipelinesByCommitHash } from "$fixtures/pipelines";
	import type { CommitSummary } from "$lib/components/repo/types";

	type Props = ComponentProps<typeof PullCommitListDiff>;

	const commits: CommitSummary[] = [
		{
			hash: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
			shortHash: "d4e5f6a7",
			subject: "tidy diff toolbar spacing",
			body: "",
			authorName: "oppi",
			authorEmail: "oppi@example.test",
			when: "2026-08-20T15:00:00Z",
			changeId: "zsuskuln"
		},
		{
			hash: "c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2",
			shortHash: "c3d4e5f6",
			subject: "fix pierre hydrate leak on version switch",
			body: "reuses `{#key diff}` so the fill pool tears down cleanly.",
			authorName: "oppi",
			authorEmail: "oppi@example.test",
			when: "2026-08-20T14:30:00Z",
			changeId: "rlvkpxrz"
		},
		{
			hash: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
			shortHash: "b2c3d4e5",
			subject: "add interdiff change-id narrowing",
			body: "",
			authorName: "anirudh",
			authorEmail: "anirudh@example.test",
			when: "2026-08-19T11:00:00Z",
			changeId: "kkmtprmw"
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullCommitListDiff",
		component: PullCommitListDiff,
		tags: ["autodocs"],
		args: { commits, commitRange: { start: 0, end: commits.length - 1 } }
	});
</script>

<script lang="ts">
	import type { Range } from "$lib/components/ui/RangeSelector.svelte";

	// the story is the owner: it holds the picked range and only moves it when
	// `oncommitCommits` asks, same as the real page's confirmCommits
	let picked = $state<Range>({ start: 0, end: commits.length - 1 });
</script>

{#snippet frame(args: Props)}
	<div class="w-150 rounded-sm border border-border-default bg-background-default p-4">
		<PullCommitListDiff {...args} />
	</div>
{/snippet}

<Story name="Whole version selected">
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story name="Narrowed to the latest commit" args={{ commitRange: { start: 0, end: 0 } }}>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story
	name="With pipeline statuses"
	args={{
		pipelineStatuses: Promise.resolve(
			pipelinesByCommitHash(commits.map((commit) => commit.hash))
		)
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story name="Interactive">
	{#snippet template(args)}
		<div
			class="w-150 space-y-2 rounded-sm border border-border-default bg-background-default p-4"
		>
			<PullCommitListDiff
				{...args}
				commitRange={picked}
				oncommitCommits={(next) => (picked = next)}
			/>
			<output class="typography-monospace-small">picked v{picked.start}..v{picked.end}</output
			>
		</div>
	{/snippet}
</Story>
