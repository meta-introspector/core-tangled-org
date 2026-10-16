<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent } from "storybook/test";
	import CommitRows from "#lib/components/repo/CommitRows.svelte";
	import CommitRow from "#lib/components/repo/CommitRow.svelte";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	const commit: CommitSummary = {
		hash: "0123456789abcdef0123456789abcdef01234567",
		shortHash: "01234567",
		subject: "web/repo: share one commit row between the log and file history",
		body: "a longer explanation hidden behind the disclosure.",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		when: "2026-08-29T09:00:00Z"
	};
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const cells = async ({ canvas }: PlayContext) => {
		await expect(canvas.getAllByTitle("Copy SHA")).toHaveLength(1);
		const chip = canvas.getAllByRole("link", { name: commit.shortHash })[0];
		await expect(chip).toHaveAttribute("href", `/alice/tangled/commit/${commit.hash}`);
		const tree = canvas.getAllByTitle("Browse repository at this commit")[0];
		await expect(tree).toHaveAttribute("href", `/alice/tangled/tree/${commit.hash}`);
	};

	const bodyExpand = async ({ canvas }: PlayContext) => {
		const toggle = canvas.getAllByRole("button", { name: "Toggle commit body" })[0];
		await expect(canvas.queryByText(/a longer explanation/)).toBeNull();
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute("aria-expanded", "true");
		const bodies = canvas.getAllByText(/a longer explanation/);
		await expect(bodies).toHaveLength(2);
		await expect(bodies.filter((body) => body.checkVisibility())).toHaveLength(1);
	};

	const { Story } = defineMeta({
		title: "Repo/CommitRow",
		component: CommitRow,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			commit
		}
	});

	const frame = "divide-y divide-border-default border-y border-border-default";
</script>

<Story name="Default" play={cells}>
	{#snippet template(args)}
		<CommitRows class={frame}><CommitRow {...args} /></CommitRows>
	{/snippet}
</Story>

<Story name="Expandable body" play={bodyExpand}>
	{#snippet template(args)}
		<CommitRows class={frame}><CommitRow {...args} /></CommitRows>
	{/snippet}
</Story>

<Story
	name="With tags and pipeline"
	args={{
		tagsByCommit: { [commit.hash]: ["v1.0.0"] },
		pipelineStatuses: Promise.resolve(pipelinesByCommitHash([commit.hash]))
	}}
>
	{#snippet template(args)}
		<CommitRows class={frame}><CommitRow {...args} /></CommitRows>
	{/snippet}
</Story>

<Story name="Unresolved author" args={{ commit: { ...commit, authorHandle: undefined, body: "" } }}>
	{#snippet template(args)}
		<CommitRows class={frame}><CommitRow {...args} /></CommitRows>
	{/snippet}
</Story>
