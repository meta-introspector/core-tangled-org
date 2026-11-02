<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import DiffStatPill from "#lib/components/repo/DiffStatPill.svelte";
	import type { PlayContext } from "#storybook/play.ts";

	const showsBoth = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("+12")).toBeVisible();
		await expect(canvas.getByText("-4")).toBeVisible();
	};

	const showsInsertionsOnly = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		await expect(canvas.getByText("+12")).toBeVisible();
		await expect(canvasElement.textContent).not.toContain("-0");
	};

	const showsDeletionsOnly = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		await expect(canvas.getByText("-4")).toBeVisible();
		await expect(canvasElement.textContent).not.toContain("+0");
	};

	const rendersNothing = async ({ canvasElement }: PlayContext<"canvasElement">) => {
		await expect(canvasElement.textContent?.trim()).toBe("");
	};

	const { Story } = defineMeta({
		title: "Repo/DiffStatPill",
		component: DiffStatPill,
		tags: ["autodocs"],
		args: {
			stat: { insertions: 12, deletions: 4, files_changed: 3 }
		}
	});
</script>

<Story name="Insertions and deletions" play={showsBoth} />

<Story
	name="Insertions only"
	args={{ stat: { insertions: 12, deletions: 0, files_changed: 1 } }}
	play={showsInsertionsOnly}
/>

<Story
	name="Deletions only"
	args={{ stat: { insertions: 0, deletions: 4, files_changed: 1 } }}
	play={showsDeletionsOnly}
/>

<Story
	name="Empty"
	args={{ stat: { insertions: 0, deletions: 0, files_changed: 0 } }}
	play={rendersNothing}
/>
