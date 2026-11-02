<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import { mirrorChangeId, toMirrorCommitDetail } from "#lib/api/knotmirror.ts";
	import { commit, mirror } from "#lib/components/repo/CommitView.samples.ts";
	import CommitView from "#lib/components/repo/CommitView.svelte";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "canvasElement">;

	const shadowText = (canvasElement: HTMLElement) =>
		[...canvasElement.querySelectorAll("diffs-container")]
			.map((host) => host.shadowRoot?.textContent ?? "")
			.join("\n");

	const fullCommit = async ({ canvas, canvasElement }: PlayContext) => {
		await expect(canvas.getByText("add a storybook fixture")).toBeVisible();
		await expect(canvas.getByText("Co-author")).toBeVisible();
		await expect(canvas.getByText("Committer")).toBeVisible();

		await expect(canvas.getByRole("button", { name: "Download commit" })).toBeVisible();

		// the filename is in the light-dom card header, the diff body in the
		// shadow root
		const fileName = await canvas.findByText("/colors.ts", {}, { timeout: 5000 });
		await expect(fileName).toBeVisible();
		await expect(fileName.parentElement).toHaveTextContent(/^src\s*\/colors\.ts$/);
		await waitFor(() => expect(shadowText(canvasElement)).toContain("palette"), {
			timeout: 5000
		});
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
			ownerHandle: "alice",
			repoName: "tangled",
			ref: "0123456789abcdef0123456789abcdef01234567",
			commit: toMirrorCommitDetail(commit),
			parent: commit.parents[0] ?? "",
			changeId: mirrorChangeId(commit) ?? "",
			mirror
		}
	});
</script>

<Story name="Full commit" play={fullCommit} />

<Story name="Split" args={{ diffStyle: "split" }} />

<Story name="Branch ref" args={{ ref: "main" }} play={hidesDownloadsForShortRef} />
