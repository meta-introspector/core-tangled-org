<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import type { NiceCommit } from "$lib/api/diff";
	import type { PullDiff, PullDiffDeps } from "$lib/api/pullDiff";
	import { toCommitDetail } from "$lib/api/repo";
	import CommitView from "$lib/components/repo/CommitView.svelte";

	const commit: NiceCommit = {
		this: "0123456789abcdef0123456789abcdef01234567",
		parent: "abcdef0123456789abcdef0123456789abcdef01",
		author: { Name: "dawn", Email: "dawn@example.test", When: "2026-07-28T09:00:00Z" },
		committer: { Name: "cheri", Email: "cheri@example.test", When: "2026-07-28T10:00:00Z" },
		message:
			"add a storybook fixture\n\nthis body is hidden until the disclosure button is pressed.\n\nCo-authored-by: riley <riley@example.test>",
		change_id: "kqpuwoxzrnvs"
	};

	// both sides inline their text, so `fetchSides` never reaches for a blob and
	// `deps` is never touched
	const deps = { ctx: {}, git: {} } as unknown as PullDiffDeps;

	const before = `export interface Palette {
	background: string;
	foreground: string;
}

export const palette: Palette = {
	background: "white",
	foreground: "black"
};
`;

	const after = `export interface Palette {
	background: string;
	foreground: string;
	accent: string;
}

export const palette: Palette = {
	background: "oklch(0.98 0 0)",
	foreground: "oklch(0.2 0 0)",
	accent: "oklch(0.62 0.18 250)"
};
`;

	const mirror = {
		deps,
		diff: {
			stat: { insertions: 6, deletions: 3, files_changed: 2 },
			contents: { oldRef: "abcdef01", newRef: "01234567" },
			files: [
				{
					key: "src/colors.ts→src/colors.ts",
					name: "src/colors.ts",
					kind: "changed",
					stat: { insertions: 6, deletions: 3 },
					lines: 12,
					sides: {
						lhs: {
							path: "src/colors.ts",
							oid: "1".repeat(40),
							isBinary: false,
							isSubmodule: false,
							size: before.length,
							content: before
						},
						rhs: {
							path: "src/colors.ts",
							oid: "2".repeat(40),
							isBinary: false,
							isSubmodule: false,
							size: after.length,
							content: after
						}
					}
				},
				{
					key: "assets/logo.png→assets/logo.png",
					name: "assets/logo.png",
					kind: "changed",
					stat: { insertions: 0, deletions: 0 },
					lines: 0,
					note: "This is a binary file and will not be displayed."
				}
			]
		} satisfies PullDiff
	};

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "canvasElement">;

	const shadowText = (canvasElement: HTMLElement) =>
		[...canvasElement.querySelectorAll("diffs-container")]
			.map((host) => host.shadowRoot?.textContent ?? "")
			.join("\n");

	const fullCommit = async ({ canvas, canvasElement }: PlayContext) => {
		await expect(canvas.getByText("add a storybook fixture")).toBeVisible();
		await expect(canvas.getByText("co-author")).toBeVisible();
		await expect(canvas.getByText("committer")).toBeVisible();

		await expect(canvas.getByRole("button", { name: "Download commit" })).toBeVisible();

		// the filename is in the light-dom card header, the diff body in the
		// shadow root
		await expect(canvas.getByText("src/colors.ts")).toBeVisible();
		await waitFor(() => expect(shadowText(canvasElement)).toContain("palette"));
		await expect(
			canvas.getByText("This is a binary file and will not be displayed.")
		).toBeVisible();
	};

	const hidesDownloadsForShortRef = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("add a storybook fixture")).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Download commit" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/CommitView",
		component: CommitView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "dawn",
			repoName: "tangled",
			ref: "0123456789abcdef0123456789abcdef01234567",
			commit: toCommitDetail(commit),
			parent: commit.parent ?? "",
			changeId: commit.change_id ?? "",
			mirror
		}
	});
</script>

<Story name="Full commit" play={fullCommit} />

<Story name="Split" args={{ diffStyle: "split" }} />

<Story name="Branch ref" args={{ ref: "main" }} play={hidesDownloadsForShortRef} />
