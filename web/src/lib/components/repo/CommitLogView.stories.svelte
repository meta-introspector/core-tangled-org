<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent } from "storybook/test";
	import CommitLogView from "#lib/components/repo/CommitLogView.svelte";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import { commit, skeletonCommits } from "#lib/components/repo/CommitLogView.samples.ts";

	const commits = Array.from({ length: 12 }, (_, index) => commit(index + 1));
	const mixedAuthors = commits.map((c, index) =>
		index % 2 === 0 ? { ...c, authorDid: "did:plc:alice", authorHandle: "alice.tngl.sh" } : c
	);
	const delayed = <T,>(value: T) => new Promise<T>((done) => setTimeout(() => done(value), 1500));
	const onPageChange = fn();
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const firstPage = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("button", { name: "Previous page" })).toHaveAttribute(
			"aria-disabled",
			"true"
		);
		const next = canvas.getByRole("button", { name: "Next page" });
		await expect(next).not.toHaveAttribute("aria-disabled");
		await expect(canvas.getByRole("button", { name: "Page 1" })).toHaveAttribute(
			"aria-current",
			"page"
		);
		await userEvent.click(next);
		await expect(onPageChange).toHaveBeenCalledWith(2);

		await expect(canvas.getAllByRole("button", { name: /^Copy SHA / })).toHaveLength(
			commits.length
		);
		await expect(canvas.getAllByTitle("Browse repository at this commit")).toHaveLength(
			commits.length
		);

		const tree = canvas.getAllByTitle("Browse repository at this commit")[0];
		await expect(tree).toHaveAttribute("href", `/alice/tangled/tree/${commits[0].hash}`);
	};

	const middlePage = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("button", { name: "Previous page" })).not.toHaveAttribute(
			"aria-disabled"
		);
		await expect(canvas.getByRole("button", { name: "Next page" })).not.toHaveAttribute(
			"aria-disabled"
		);
		await expect(canvas.getByRole("button", { name: "Page 4" })).toHaveAttribute(
			"aria-current",
			"page"
		);
	};

	const bodyExpand = async ({ canvas }: PlayContext) => {
		// desktop and mobile rows each render a toggle
		const toggle = canvas.getAllByRole("button", { name: "Toggle commit body" })[0];
		await expect(canvas.queryByText(/a longer explanation/)).toBeNull();
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute("aria-expanded", "true");
		await expect(canvas.getAllByText(/a longer explanation/).length).toBeGreaterThan(0);
	};

	const emptyLog = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("No commits at main.")).toBeVisible();
		await expect(canvas.queryByRole("navigation", { name: "Pagination" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/CommitLogView",
		component: CommitLogView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			ref: "main",
			commits,
			tagsByCommit: {
				[commits[0].hash]: ["v1.0.0"]
			},
			page: 1,
			pageCount: 5,
			onPageChange
		}
	});
</script>

<Story name="First page" play={firstPage} />
<Story
	name="Pipeline statuses"
	args={{
		pipelineStatuses: Promise.resolve(pipelinesByCommitHash(commits.map((c) => c.hash)))
	}}
/>
<Story
	name="Streamed pipeline statuses"
	args={{
		commits: mixedAuthors,
		hasCi: true,
		tagsByCommit: delayed({ [commits[0].hash]: ["v1.0.0"] }),
		pipelineStatuses: delayed(pipelinesByCommitHash(commits.map((c) => c.hash)))
	}}
/>
<Story name="Skeleton fixture" args={{ commits: skeletonCommits }} />
<Story name="Middle page" args={{ page: 4 }} play={middlePage} />
<Story name="Expandable body" play={bodyExpand} />
<Story name="Empty log" args={{ commits: [], pageCount: 1 }} play={emptyLog} />
