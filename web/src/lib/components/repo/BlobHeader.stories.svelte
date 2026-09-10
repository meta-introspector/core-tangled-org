<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import BlobHeader from "$lib/components/repo/BlobHeader.svelte";

	type PlayContext = Pick<
		StoryContext<Record<string, unknown>>,
		"canvas" | "canvasElement" | "userEvent"
	>;

	const copiesContents = async ({ canvas, userEvent }: PlayContext) => {
		const written: string[] = [];
		Object.defineProperty(navigator, "clipboard", {
			value: { writeText: async (text: string) => written.push(text) },
			configurable: true
		});
		await userEvent.click(canvas.getByRole("button", { name: "Copy contents" }));
		await expect(written).toEqual(["export const answer = 42;\n"]);

		const download = canvas.getByRole("link", { name: "Download" });
		await expect(download).toHaveAttribute("download", "BlobView.svelte");
	};

	const linksToRaw = async ({ canvas }: PlayContext) => {
		const raw = canvas.getByRole("link", { name: "Open raw file" });
		await expect(raw).toHaveAttribute(
			"href",
			"/dawn/tangled/raw/main/web/src/lib/components/repo/BlobView.svelte"
		);
		await expect(raw).toHaveAttribute("target", "_blank");
	};

	const showsLanguageChip = async ({ canvas, canvasElement }: PlayContext) => {
		await expect(canvas.getByText("Svelte")).toBeVisible();
		await expect(canvasElement.querySelector(".size-2.rounded-full")).not.toBeNull();
	};

	const flipsView = async ({ canvas, userEvent }: PlayContext) => {
		const source = canvas.getByRole("button", { name: "View source" });
		const preview = canvas.getByRole("button", { name: "View rendered" });
		await expect(preview).toHaveAttribute("aria-pressed", "true");
		await userEvent.click(source);
		await expect(source).toHaveAttribute("aria-pressed", "true");
		await expect(preview).toHaveAttribute("aria-pressed", "false");
	};

	const { Story } = defineMeta({
		title: "Repo/BlobHeader",
		component: BlobHeader,
		tags: ["autodocs"],
		args: {
			repo: { ownerHandle: "dawn", repoName: "tangled", ref: "main" },
			path: "web/src/lib/components/repo/BlobView.svelte",
			rawHref: "/dawn/tangled/raw/main/web/src/lib/components/repo/BlobView.svelte",
			historyHref: "/dawn/tangled/history/main/web/src/lib/components/repo/BlobView.svelte",
			kind: "code",
			sizeLabel: "4.2 kB",
			lines: 87,
			copyText: "export const answer = 42;\n"
		}
	});
</script>

<Story name="Code file" play={copiesContents} />

<Story name="Raw link" play={linksToRaw} />

<Story
	name="Language chip"
	args={{ path: "web/src/App.svelte", language: "Svelte" }}
	play={showsLanguageChip}
/>

<Story
	name="Markdown rendered"
	args={{ kind: "markup", path: "docs/guide.md", view: "rendered" }}
	play={flipsView}
/>

<Story
	name="Wrap toggle"
	args={{ showWrap: true }}
	play={async ({ canvas, userEvent }: PlayContext) => {
		const toggle = canvas.getByRole("checkbox", { name: "Wrap" });
		await expect(toggle).not.toBeChecked();
		await userEvent.click(toggle);
		await expect(toggle).toBeChecked();
	}}
/>

<Story
	name="Submodule"
	args={{
		kind: "submodule",
		path: "vendor/spindle",
		sizeLabel: null,
		lines: null,
		copyText: null
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("spindle")).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "Download" })).toBeNull();
		await expect(canvas.queryByRole("link", { name: "Open raw file" })).toBeNull();
	}}
/>

<Story
	name="Standalone record"
	args={{
		repo: null,
		path: "discord-compact-composer.css",
		rawHref: "/strings/ptr.pet/3mrkjth7weu22/raw",
		historyHref: null,
		kind: "code",
		language: "CSS",
		sizeLabel: "1.8 kB",
		lines: 68
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("discord-compact-composer.css")).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "File history" })).toBeNull();
		await expect(canvas.getByRole("link", { name: "Download" })).toHaveAttribute(
			"download",
			"discord-compact-composer.css"
		);
	}}
/>
