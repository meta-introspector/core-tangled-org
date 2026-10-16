<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import DiffFileTree from "#lib/components/repo/DiffFileTree.svelte";

	const nestedFiles = [
		{ name: "src/lib/components/repo/DiffView.svelte" },
		{ name: "src/lib/components/repo/DiffStatPill.svelte" },
		{ name: "src/lib/api/diff.ts" },
		{ name: "package.json" }
	];

	type PlayContext = Pick<
		StoryContext<Record<string, unknown>>,
		"canvas" | "canvasElement" | "userEvent"
	>;

	const nestedTree = async ({ canvas, canvasElement, userEvent }: PlayContext) => {
		await expect(canvas.getByRole("link", { name: "DiffView.svelte" })).toHaveAttribute(
			"href",
			"#file-src%2Flib%2Fcomponents%2Frepo%2FDiffView.svelte"
		);
		await expect(canvas.getByRole("link", { name: "package.json" })).toHaveAttribute(
			"href",
			"#file-package.json"
		);
		await expect(canvas.getByText("repo")).toBeVisible();
		expect(canvasElement.querySelectorAll("[aria-expanded]").length).toBe(5);

		const firstDir = canvas.getByRole("button", { name: "src" });
		await expect(firstDir).toHaveAttribute("aria-expanded", "true");
		await userEvent.click(firstDir);
		await expect(firstDir).toHaveAttribute("aria-expanded", "false");
	};

	const flatList = async ({ canvas, canvasElement }: PlayContext) => {
		expect(canvasElement.querySelector("[aria-expanded]")).toBeNull();
		await expect(canvas.getAllByRole("link")).toHaveLength(2);
	};

	const { Story } = defineMeta({
		title: "Repo/DiffFileTree",
		component: DiffFileTree,
		tags: ["autodocs"],
		args: { files: nestedFiles }
	});
</script>

<Story name="Nested directories" play={nestedTree} />

<Story
	name="Flat files"
	args={{ files: [{ name: "README.md" }, { name: "package.json" }] }}
	play={flatList}
/>

<Story name="Empty" args={{ files: [] }} />
