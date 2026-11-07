<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import type { ComponentProps } from "svelte";
	import PullCommitList from "#lib/components/repo/pulls/PullCommitList.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import { commitRows } from "#fixtures/pullCommitRows.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	type Props = ComponentProps<typeof PullCommitList>;

	const stats = [
		{ insertions: 4, deletions: 9 },
		{ insertions: 12, deletions: 3 },
		{ insertions: 148, deletions: 0 }
	];
	const commits: CommitSummary[] = commitRows.map((commit, i) => ({ ...commit, stat: stats[i] }));

	const adorned = commits.map((commit, i) => ({
		...commit,
		commentCount: [2, 0, 7, 1][i],
		stat: commit.stat ?? { insertions: 1, deletions: 1 }
	}));

	const pipelineStatuses = Promise.resolve(
		pipelinesByCommitHash(commits.map((commit) => commit.hash))
	);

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
	let narrowed = $state("");
</script>

{#snippet frame(args: Props)}
	<Card padding="small" class="w-full">
		<PullCommitList {...args} />
	</Card>
{/snippet}

<Story name="Whole version selected" template={frame} />

<Story
	name="Narrowed to the latest commit"
	args={{
		selection: { mode: "range", range: { start: 0, end: 0 }, oncommit: () => {} }
	}}
	template={frame}
/>

<Story
	name="Every commit picked"
	args={{
		selection: {
			mode: "range",
			range: { start: 0, end: commits.length - 1 },
			oncommit: () => {}
		}
	}}
	template={frame}
/>

<Story
	name="Single author"
	args={{ commits: commits.filter((commit) => commit.authorName === "alice") }}
	template={frame}
/>

<!-- a count only shows when there is something to count -->
<Story
	name="Comment counts"
	args={{
		commits: commits.map((commit, i) => ({ ...commit, commentCount: [0, 3, 0, 12][i] }))
	}}
	template={frame}
/>

<Story
	name="With pipeline statuses"
	args={{
		ownerHandle: "alice.tngl.sh",
		repoName: "dotfiles",
		pipelineStatuses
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
	template={frame}
/>

<!-- every adornment a row can carry at once: avatar, body toggle, CI, comments and a stat -->
<Story
	name="Everything on a row"
	args={{
		commits: adorned,
		pipelineStatuses
	}}
	template={frame}
/>

<!-- the subject gives way first: it truncates so the counts and stats keep their columns -->
<Story
	name="Long commit messages"
	args={{
		commits: adorned.map((commit, i) => ({
			...commit,
			subject: [
				"web/components: rework the diff toolbar so the file tree, version picker and stat pill share one row without wrapping on narrow viewports",
				"fix pierre hydrate leak on version switch by tearing the fill pool down inside the keyed block instead of on destroy",
				"add interdiff change-id narrowing, including the url slot, the row focus handling and the fallback for repos without change ids",
				commit.subject
			][i]
		})),
		pipelineStatuses
	}}
	template={frame}
/>

<!-- below the sm breakpoint a row keeps only the avatar and the subject -->
<Story
	name="Narrow screen"
	globals={{ viewport: { value: "mobile1", isRotated: false } }}
	args={{
		commits: adorned,
		pipelineStatuses
	}}
	template={frame}
/>

<Story
	name="All changes selected"
	args={{ selection: { mode: "change", changeId: "", onselect: () => {} } }}
	template={frame}
/>

<Story
	name="One change selected"
	args={{ selection: { mode: "change", changeId: "rlvkpxrz", onselect: () => {} } }}
	template={frame}
/>

<Story name="Interactive range">
	{#snippet template(args)}
		<Card padding="small" class="w-full space-y-xs">
			<PullCommitList
				{...args}
				selection={{
					mode: "range",
					range: picked,
					oncommit: (next) => {
						picked = next;
					}
				}}
			/>
			<output class="typography-monospace-small">picked v{picked.start}..v{picked.end}</output
			>
		</Card>
	{/snippet}
</Story>

<!-- the subject stays selectable: a click on it picks the commit, a drag across it doesn't,
     and the keyboard reaches the same pick through each row's button -->
<Story
	name="Interactive change"
	play={async ({ canvas, userEvent }) => {
		const output = canvas.getByText(/narrowed to/);
		await userEvent.click(canvas.getByText("tidy diff toolbar spacing"));
		await expect(output).toHaveTextContent("narrowed to zsuskuln");

		const subject = canvas.getByText("add interdiff change-id narrowing");
		await userEvent.pointer([
			{ keys: "[MouseLeft>]", target: subject, offset: 4 },
			{ target: subject, offset: 20 },
			{ keys: "[/MouseLeft]", target: subject, offset: 20 }
		]);
		await expect(getSelection()?.toString()).toContain("interdiff");
		await expect(output).toHaveTextContent("narrowed to zsuskuln");
		getSelection()?.removeAllRanges();

		canvas.getByRole("button", { name: "Show changes in c3d4e5f6" }).focus();
		await userEvent.keyboard("{Enter}");
		await expect(output).toHaveTextContent("narrowed to rlvkpxrz");
	}}
>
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
