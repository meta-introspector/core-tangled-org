<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import PullCommitList from "$lib/components/repo/pulls/PullCommitList.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import { pipelinesByCommitHash } from "$fixtures/pipelines";
	import type { CommitSummary } from "$lib/components/repo/types";

	type Props = ComponentProps<typeof PullCommitList>;

	const commits: CommitSummary[] = [
		{
			hash: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
			shortHash: "d4e5f6a7",
			subject: "tidy diff toolbar spacing",
			body: "",
			authorName: "oppi",
			authorEmail: "oppi@example.test",
			when: "2026-08-20T15:00:00Z",
			changeId: "zsuskuln",
			stat: { insertions: 4, deletions: 9 }
		},
		{
			hash: "c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2",
			shortHash: "c3d4e5f6",
			subject: "fix pierre hydrate leak on version switch",
			body: "reuses `{#key diff}` so the fill pool tears down cleanly.",
			authorName: "oppi",
			authorEmail: "oppi@example.test",
			when: "2026-08-20T14:30:00Z",
			changeId: "rlvkpxrz",
			stat: { insertions: 12, deletions: 3 }
		},
		{
			hash: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
			shortHash: "b2c3d4e5",
			subject: "add interdiff change-id narrowing",
			body: "",
			authorName: "anirudh",
			authorEmail: "anirudh@example.test",
			when: "2026-08-19T11:00:00Z",
			changeId: "kkmtprmw",
			stat: { insertions: 148, deletions: 0 }
		},
		{
			// a repo without jj change ids has no stable identity to narrow to
			hash: "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0",
			shortHash: "a1b2c3d4",
			subject: "wip: sketch pull diff toolbar",
			body: "",
			authorName: "anirudh",
			authorEmail: "anirudh@example.test",
			when: "2026-08-18T09:00:00Z"
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullCommitList",
		component: PullCommitList,
		tags: ["autodocs"],
		args: {
			commits,
			selection: {
				mode: "range",
				range: { start: 0, end: commits.length },
				oncommit: () => {}
			}
		}
	});
</script>

<script lang="ts">
	import type { Range } from "$lib/components/ui/RangeSelector.svelte";

	// the story is the owner: it holds the picked range and only moves it when
	// `oncommit` asks, same as the real page's confirmCommits
	let picked = $state<Range>({ start: 0, end: commits.length });
	let narrowed = $state("");
</script>

{#snippet frame(args: Props)}
	<Card padding="small" class="w-150">
		<PullCommitList {...args} />
	</Card>
{/snippet}

<Story name="Whole version selected">
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story
	name="Narrowed to the latest commit"
	args={{
		selection: { mode: "range", range: { start: 0, end: 1 }, oncommit: () => {} }
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story
	name="Single author"
	args={{ commits: commits.filter((commit) => commit.authorName === "oppi") }}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- a count only shows when there is something to count -->
<Story
	name="Comment counts"
	args={{
		commits: commits.map((commit, i) => ({ ...commit, commentCount: [0, 3, 0, 12][i] }))
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- a body that is only a sign-off trades the toggle for the indicator; a body with
     prose keeps both -->
<Story
	name="Signed off"
	args={{
		commits: commits.map((commit, i) => ({
			...commit,
			body: [
				"Signed-off-by: oppi <oppi@example.test>",
				`${commit.body}\n\nSigned-off-by: oppi <oppi@example.test>`,
				"Signed-off-by: anirudh <anirudh@example.test>\nSigned-off-by: oppi <oppi@example.test>",
				""
			][i]
		}))
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story name="Showing commit hashes" args={{ showChangeIds: false }}>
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

<Story
	name="All changes selected"
	args={{ selection: { mode: "change", changeId: "", onselect: () => {} } }}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story
	name="One change selected"
	args={{ selection: { mode: "change", changeId: "rlvkpxrz", onselect: () => {} } }}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story name="Interactive range">
	{#snippet template(args)}
		<Card padding="small" class="w-150 space-y-2">
			<PullCommitList
				{...args}
				selection={{
					mode: "range",
					range: picked,
					oncommit: (next) => (picked = next)
				}}
			/>
			<output class="typography-monospace-small">picked v{picked.start}..v{picked.end}</output
			>
		</Card>
	{/snippet}
</Story>

<Story name="Interactive change">
	{#snippet template(args)}
		<Card padding="small" class="w-150 space-y-2">
			<PullCommitList
				{...args}
				selection={{
					mode: "change",
					changeId: narrowed,
					onselect: (next) => (narrowed = next)
				}}
			/>
			<output class="typography-monospace-small">
				narrowed to {narrowed || "all changes"}
			</output>
		</Card>
	{/snippet}
</Story>
