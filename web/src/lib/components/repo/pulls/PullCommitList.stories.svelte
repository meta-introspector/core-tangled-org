<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import type { ComponentProps } from "svelte";
	import PullCommitList from "#lib/components/repo/pulls/PullCommitList.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	type Props = ComponentProps<typeof PullCommitList>;

	const commits: CommitSummary[] = [
		{
			hash: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
			shortHash: "d4e5f6a7",
			subject: "tidy diff toolbar spacing",
			body: "",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-08-20T15:00:00Z",
			changeId: "zsuskuln",
			stat: { insertions: 4, deletions: 9 }
		},
		{
			hash: "c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2",
			shortHash: "c3d4e5f6",
			subject: "fix pierre hydrate leak on version switch",
			body: "reuses `{#key diff}` so the fill pool tears down cleanly.",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-08-20T14:30:00Z",
			changeId: "rlvkpxrz",
			stat: { insertions: 12, deletions: 3 }
		},
		{
			hash: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
			shortHash: "b2c3d4e5",
			subject: "add interdiff change-id narrowing",
			body: "",
			authorName: "bob",
			authorEmail: "bob@tangled.org",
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
			authorName: "bob",
			authorEmail: "bob@tangled.org",
			when: "2026-08-18T09:00:00Z"
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullCommitList",
		component: PullCommitList,
		tags: ["autodocs"],
		args: {
			ownerHandle: "tangled.org",
			repoName: "core",
			commits,
			selection: {
				mode: "range",
				range: { start: 0, end: commits.length - 1 },
				whole: true,
				oncommit: () => {}
			}
		}
	});
</script>

<script lang="ts">
	import type { Range } from "#lib/components/ui/RangeSelector.svelte";

	// the story is the owner: it holds the picked range and only moves it when
	// `oncommit` asks, same as the real page's confirmCommits
	let picked = $state<Range>({ start: 0, end: commits.length - 1 });
	let pickedWhole = $state(true);
	let narrowed = $state("");
</script>

{#snippet frame(args: Props)}
	<Card padding="small" class="w-full">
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
		selection: { mode: "range", range: { start: 0, end: 0 }, whole: false, oncommit: () => {} }
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story
	name="Every commit picked"
	args={{
		selection: {
			mode: "range",
			range: { start: 0, end: commits.length - 1 },
			whole: false,
			oncommit: () => {}
		}
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story
	name="Single author"
	args={{ commits: commits.filter((commit) => commit.authorName === "alice") }}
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
				"Signed-off-by: alice <alice@tangled.org>",
				`${commit.body}\n\nSigned-off-by: alice <alice@tangled.org>`,
				"Signed-off-by: bob <bob@tangled.org>\nSigned-off-by: alice <alice@tangled.org>",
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
		ownerHandle: "alice.tngl.sh",
		repoName: "dotfiles",
		pipelineStatuses: Promise.resolve(
			pipelinesByCommitHash(commits.map((commit) => commit.hash))
		)
	}}
	play={async ({ canvasElement }) => {
		await waitFor(() =>
			expect(canvasElement.querySelectorAll('a[href*="/pipelines/"]').length).toBeGreaterThan(
				0
			)
		);
		for (const link of canvasElement.querySelectorAll('a[href*="/pipelines/"]')) {
			await expect(link.getAttribute("href")).toMatch(
				/^\/alice\.tngl\.sh\/dotfiles\/pipelines\//
			);
		}
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- every adornment a row can carry at once: avatar, body toggle, CI, comments and a stat -->
<Story
	name="Everything on a row"
	args={{
		commits: commits.map((commit, i) => ({
			...commit,
			commentCount: [2, 0, 7, 1][i],
			stat: [
				{ insertions: 4, deletions: 9 },
				{ insertions: 12, deletions: 3 },
				{ insertions: 148, deletions: 0 },
				{ insertions: 1, deletions: 1 }
			][i]
		})),
		pipelineStatuses: Promise.resolve(
			pipelinesByCommitHash(commits.map((commit) => commit.hash))
		)
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- the subject gives way first: it truncates so the counts and stats keep their columns -->
<Story
	name="Long commit messages"
	args={{
		commits: commits.map((commit, i) => ({
			...commit,
			subject: [
				"web/components: rework the diff toolbar so the file tree, version picker and stat pill share one row without wrapping on narrow viewports",
				"fix pierre hydrate leak on version switch by tearing the fill pool down inside the keyed block instead of on destroy",
				"add interdiff change-id narrowing, including the url slot, the row focus handling and the fallback for repos without change ids",
				commit.subject
			][i],
			commentCount: [2, 0, 7, 1][i],
			stat: [
				{ insertions: 4, deletions: 9 },
				{ insertions: 12, deletions: 3 },
				{ insertions: 148, deletions: 0 },
				{ insertions: 1, deletions: 1 }
			][i]
		})),
		pipelineStatuses: Promise.resolve(
			pipelinesByCommitHash(commits.map((commit) => commit.hash))
		)
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- below the sm breakpoint a row keeps only the avatar and the subject -->
<Story
	name="Narrow screen"
	globals={{ viewport: { value: "mobile1", isRotated: false } }}
	args={{
		commits: commits.map((commit, i) => ({
			...commit,
			commentCount: [2, 0, 7, 1][i],
			stat: [
				{ insertions: 4, deletions: 9 },
				{ insertions: 12, deletions: 3 },
				{ insertions: 148, deletions: 0 },
				{ insertions: 1, deletions: 1 }
			][i]
		})),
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
		<Card padding="small" class="w-full space-y-xs">
			<PullCommitList
				{...args}
				selection={{
					mode: "range",
					range: picked,
					whole: pickedWhole,
					oncommit: (next, whole) => {
						picked = next;
						pickedWhole = whole;
					}
				}}
			/>
			<output class="typography-monospace-small">picked v{picked.start}..v{picked.end}</output
			>
		</Card>
	{/snippet}
</Story>

<Story name="Interactive change">
	{#snippet template(args)}
		<Card padding="small" class="w-full space-y-xs">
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
