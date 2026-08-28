<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import PullCommitListInterdiff from "./PullCommitListInterdiff.svelte";
	import { pipelinesByCommitHash } from "$fixtures/pipelines";
	import type { CommitSummary } from "$lib/components/repo/types";

	type Props = ComponentProps<typeof PullCommitListInterdiff>;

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
		title: "Repo/Pulls/PullCommitListInterdiff",
		component: PullCommitListInterdiff,
		tags: ["autodocs"],
		args: { commits, changeId: "" }
	});
</script>

<script lang="ts">
	let picked = $state("");
</script>

{#snippet frame(args: Props)}
	<div class="w-150 rounded-sm border border-border-default bg-background-default p-4">
		<PullCommitListInterdiff {...args} onselect={() => {}} />
	</div>
{/snippet}

<Story name="All changes selected">
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story name="One change selected" args={{ changeId: "rlvkpxrz" }}>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- the commit with no change id renders muted and is not clickable -->
<Story name="Commit without a change id" args={{ changeId: "" }}>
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
			<PullCommitListInterdiff
				{...args}
				changeId={picked}
				onselect={(next) => (picked = next)}
			/>
			<output class="typography-monospace-small">
				narrowed to {picked || "all changes"}
			</output>
		</div>
	{/snippet}
</Story>
