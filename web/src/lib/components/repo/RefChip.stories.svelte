<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import RefChip from "#lib/components/repo/RefChip.svelte";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const linksToTree = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("at")).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Browse main" })).toHaveAttribute(
			"href",
			"/alice/tangled/tree/main"
		);
	};

	const encodesRef = async ({ canvas }: PlayContext) => {
		await expect(
			canvas.getByRole("link", { name: "Browse feature/split-diffs" })
		).toHaveAttribute("href", "/alice/tangled/tree/feature%2Fsplit-diffs");
	};

	const namesTheCommit = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("at commit")).toBeVisible();
		const link = canvas.getByRole("link", { name: "Browse commit a76742de" });
		await expect(link).toHaveTextContent("a76742de");
		await expect(link).toHaveAttribute(
			"href",
			"/alice/tangled/tree/a76742de1f9c4b0e8a3d5f6072819abcdef01234"
		);
	};

	const { Story } = defineMeta({
		title: "Repo/RefChip",
		component: RefChip,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			ref: "main"
		}
	});
</script>

<Story name="Branch" play={linksToTree} />
<Story name="Branch with slash" args={{ ref: "feature/split-diffs" }} play={encodesRef} />
<Story
	name="Commit"
	args={{ ref: "a76742de1f9c4b0e8a3d5f6072819abcdef01234" }}
	play={namesTheCommit}
/>
