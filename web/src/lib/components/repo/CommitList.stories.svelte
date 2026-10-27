<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import CommitList from "#lib/components/repo/CommitList.svelte";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	const commits: CommitSummary[] = [
		{
			hash: "0123456789abcdef0123456789abcdef01234567",
			shortHash: "01234567",
			subject: "add a storybook fixture",
			body: "this body is hidden until the disclosure button is pressed.",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-07-28T09:00:00Z",
			changeId: "kqpuwoxz"
		},
		{
			hash: "abcdef0123456789abcdef0123456789abcdef01",
			shortHash: "abcdef01",
			subject: "document the repository view",
			body: "",
			authorName: "alice",
			authorEmail: "alice@tangled.org",
			when: "2026-07-27T09:00:00Z"
		}
	];
	const signOff = "Signed-off-by: alice <alice@tangled.org>";
	const signedCommits: CommitSummary[] = [
		{ ...commits[0], body: `${commits[0].body}\n\n${signOff}` },
		{ ...commits[1], body: signOff },
		{ ...commits[0], hash: "1".repeat(40), shortHash: "11111111", body: commits[0].body },
		{ ...commits[1], hash: "2".repeat(40), shortHash: "22222222" }
	];
	const longSubject =
		"web/repo: rework the commit list so that subjects too long for one row wrap onto a second line and are truncated there, keeping the disclosure button for the commit body at the end of the visible text instead of pushing it onto the metadata row below, and make sure nothing overflows at any width";
	const longCommits: CommitSummary[] = [
		{ ...commits[0], subject: longSubject },
		{ ...commits[1], subject: longSubject },
		{
			...commits[0],
			hash: "3".repeat(40),
			shortHash: "33333333",
			subject: `fix ${"a".repeat(400)}`
		}
	];
	const minimalCommit = { ...commits[1], authorName: "", when: "", changeId: undefined };
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "userEvent">;

	const expandBody = async ({ canvas, userEvent }: PlayContext) => {
		const toggle = canvas.getByRole("button", { name: "Toggle commit body" });
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute("aria-expanded", "true");
		await expect(
			canvas.getByText("this body is hidden until the disclosure button is pressed.")
		).toBeVisible();
	};

	const { Story } = defineMeta({
		title: "Repo/CommitList",
		component: CommitList,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			commits,
			tagsByCommit: {
				"0123456789abcdef0123456789abcdef01234567": ["v1.0.0"]
			},
			pipelineStatuses: Promise.resolve(
				pipelinesByCommitHash(commits.map((commit) => commit.hash))
			)
		}
	});
</script>

<Story name="Disclosure body and tag" play={expandBody} />
<Story name="Missing optional metadata" args={{ commits: [minimalCommit] }} />
<Story name="No commits" args={{ commits: [] }} />
<Story name="Sign-offs" args={{ commits: signedCommits, tagsByCommit: {} }} />
<Story name="Long titles" args={{ commits: longCommits, tagsByCommit: {} }} />
