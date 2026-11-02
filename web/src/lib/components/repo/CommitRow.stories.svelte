<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { expect, userEvent } from "storybook/test";
	import CommitRows from "#lib/components/repo/CommitRows.svelte";
	import CommitRow from "#lib/components/repo/CommitRow.svelte";
	import { commit as baseCommit } from "#fixtures/commits.ts";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const commit: CommitSummary = {
		...baseCommit,
		subject: "web/repo: share one commit row between the log and file history",
		body: "a longer explanation hidden behind the disclosure.",
		when: "2026-08-29T09:00:00Z"
	};

	const cells = async ({ canvas }: PlayContext) => {
		await expect(
			canvas.getAllByRole("button", { name: `Copy SHA ${commit.shortHash}` })
		).toHaveLength(1);
		const tree = canvas.getAllByTitle("Browse repository at this commit")[0];
		await expect(tree).toHaveAttribute("href", `/alice/tangled/tree/${commit.hash}`);
	};

	const bodyExpand = async ({ canvas }: PlayContext) => {
		const toggle = canvas.getAllByRole("button", { name: "Toggle commit body" })[0];
		await expect(canvas.queryByText(/a longer explanation/)).toBeNull();
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute("aria-expanded", "true");
		await expect(canvas.getByText(/a longer explanation/)).toBeVisible();
	};

	const defaultRow = async (context: PlayContext) => {
		await cells(context);
		await bodyExpand(context);
	};

	const { Story } = defineMeta({
		title: "Repo/CommitRow",
		component: CommitRow,
		tags: ["autodocs"],
		render: template,
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			commit
		}
	});

	const frame = "divide-y divide-border-default border-y border-border-default";
</script>

{#snippet template(args: ComponentProps<typeof CommitRow>)}
	<CommitRows class={frame}><CommitRow {...args} /></CommitRows>
{/snippet}

<Story name="Default" play={defaultRow} />

<Story
	name="With tags and pipeline"
	args={{
		tagsByCommit: { [commit.hash]: ["v1.0.0"] },
		pipelineStatuses: Promise.resolve(pipelinesByCommitHash([commit.hash]))
	}}
/>

<Story
	name="Verified signature"
	args={{
		commit: {
			...commit,
			signature: "verified",
			signatureFingerprint: "SHA256:nl3punQPD868Sq8Stum715YJLLlFFcWmV0oBprNGyes",
			committerDid: "did:plc:alice",
			committerHandle: "alice.tngl.sh"
		}
	}}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("img", { name: "Verified signature" })).toBeVisible();
	}}
/>

<Story name="Sign-offs">
	{#snippet template(args)}
		{@const signOff = "Signed-off-by: alice <alice@tangled.org>"}
		<CommitRows class={frame}>
			<CommitRow {...args} commit={{ ...commit, body: `${commit.body}\n\n${signOff}` }} />
			<CommitRow
				{...args}
				commit={{ ...commit, hash: "1".repeat(40), shortHash: "11111111", body: signOff }}
			/>
			<CommitRow
				{...args}
				commit={{ ...commit, hash: "2".repeat(40), shortHash: "22222222" }}
			/>
			<CommitRow
				{...args}
				commit={{ ...commit, hash: "3".repeat(40), shortHash: "33333333", body: "" }}
			/>
		</CommitRows>
	{/snippet}
</Story>
