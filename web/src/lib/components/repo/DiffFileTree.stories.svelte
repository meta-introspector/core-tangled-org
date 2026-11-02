<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import DiffFileTree from "#lib/components/repo/DiffFileTree.svelte";
	import type { PlayContext } from "#storybook/play.ts";

	const nestedFiles = [
		{ name: "src/lib/components/repo/DiffView.svelte" },
		{ name: "src/lib/components/repo/DiffStatPill.svelte" },
		{ name: "src/lib/api/diff.ts" },
		{ name: "package.json" }
	];

	const nestedTree = async ({
		canvas,
		canvasElement,
		userEvent
	}: PlayContext<"canvas" | "canvasElement" | "userEvent">) => {
		await expect(canvas.getByRole("link", { name: "DiffView.svelte" })).toHaveAttribute(
			"href",
			"#file-src/lib/components/repo/DiffView.svelte"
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

	const flatList = async ({ canvas, canvasElement }: PlayContext<"canvas" | "canvasElement">) => {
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
