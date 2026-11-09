<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import RefChip from "#lib/components/repo/RefChip.svelte";
	import type { PlayContext } from "#storybook/play.ts";

	const namesTheBranch = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("at")).toBeVisible();
		await expect(canvas.getByText("main")).toHaveAttribute("title", "main");
		await expect(canvas.queryByRole("link")).toBeNull();
	};

	const keepsTheSlash = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("feature/split-diffs")).toBeVisible();
	};

	const namesTheCommit = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("at commit")).toBeVisible();
		await expect(canvas.getByText("a76742de")).toHaveAttribute(
			"title",
			"a76742de1f9c4b0e8a3d5f6072819abcdef01234"
		);
	};

	const opensTheTree = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "at main" })).toHaveAttribute(
			"href",
			"/alice/tangled/tree/main"
		);
	};

	const { Story } = defineMeta({
		title: "Repo/RefChip",
		component: RefChip,
		tags: ["autodocs"],
		args: {
			ref: "main"
		}
	});
</script>

<Story name="Branch" play={namesTheBranch} />
<Story name="Link" args={{ href: "/alice/tangled/tree/main" }} play={opensTheTree} />
<Story name="Branch with slash" args={{ ref: "feature/split-diffs" }} play={keepsTheSlash} />
<Story
	name="Commit"
	args={{ ref: "a76742de1f9c4b0e8a3d5f6072819abcdef01234" }}
	play={namesTheCommit}
/>
