<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import BlobHeader from "#lib/components/repo/BlobHeader.svelte";
	import DatasetToggle from "#storybook/DatasetToggle.svelte";
	import { stubClipboard } from "#storybook/clipboard.ts";
	import {
		blobHeaderDatasets,
		type BlobHeaderDatasetName
	} from "#fixtures/blobHeaderWorstCase.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const copiesContents = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		const written: string[] = [];
		stubClipboard(async (text) => {
			written.push(text);
		});
		await userEvent.click(canvas.getByRole("button", { name: "Copy contents" }));
		await expect(written).toEqual(["export const answer = 42;\n"]);

		const download = canvas.getByRole("link", { name: "Download" });
		await expect(download).toHaveAttribute("download", "BlobView.svelte");
		await expect(download).toHaveAttribute(
			"href",
			"/alice/tangled/raw/main/web/src/lib/components/repo/BlobView.svelte?download"
		);
	};

	const linksToRaw = async ({ canvas }: PlayContext) => {
		const raw = canvas.getByRole("link", { name: "Open raw file" });
		await expect(raw).toHaveAttribute(
			"href",
			"/alice/tangled/raw/main/web/src/lib/components/repo/BlobView.svelte"
		);
		await expect(raw).toHaveAttribute("target", "_blank");
	};

	const codeFile = async (context: PlayContext<"canvas" | "userEvent">) => {
		await copiesContents(context);
		await linksToRaw(context);
	};

	const showsLanguageChip = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		await expect(canvas.getByText("Svelte")).toBeVisible();
		await expect(canvasElement.querySelector(".size-2.rounded-full")).not.toBeNull();
	};

	const flipsView = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		const source = canvas.getByRole("radio", { name: "View source" });
		const preview = canvas.getByRole("radio", { name: "View rendered" });
		await expect(preview).toBeChecked();
		await userEvent.click(source);
		await expect(source).toBeChecked();
		await expect(preview).not.toBeChecked();
	};

	const datasetOptions: { value: BlobHeaderDatasetName; label: string }[] = [
		{ value: "demo", label: "Demo data" },
		{ value: "worst", label: "Worst case" },
		{ value: "markup", label: "Markup" },
		{ value: "commit", label: "Commit, one line" },
		{ value: "empty", label: "Empty" },
		{ value: "image", label: "Image" },
		{ value: "string", label: "String" }
	];

	const { Story } = defineMeta({
		title: "Repo/BlobHeader",
		component: BlobHeader,
		tags: ["autodocs"],
		args: {
			repo: { ownerHandle: "alice", repoName: "tangled", ref: "main" },
			path: "web/src/lib/components/repo/BlobView.svelte",
			rawHref: "/alice/tangled/raw/main/web/src/lib/components/repo/BlobView.svelte",
			historyHref: "/alice/tangled/history/main/web/src/lib/components/repo/BlobView.svelte",
			kind: "code",
			sizeLabel: "4.2 kB",
			lines: 87,
			copyText: "export const answer = 42;\n"
		}
	});
</script>

<Story name="Code file" play={codeFile} />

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
	play={async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		await userEvent.click(canvas.getByRole("button", { name: "More file options" }));
		const toggle = canvas.getByRole("switch", { name: "Wrap lines" });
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
		rawHref: "/strings/erin.tngl.sh/3mrkjth7weu22/raw",
		historyHref: null,
		kind: "code",
		language: "CSS",
		sizeLabel: "1.8 kB",
		lines: 68
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("CSS")).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "File history" })).toBeNull();
		await expect(canvas.getByRole("link", { name: "Download" })).toHaveAttribute(
			"download",
			"discord-compact-composer.css"
		);
	}}
/>

<Story
	name="Datasets"
	globals={{ a11y: { manual: true } }}
	args={{ dataset: "worst" } as never}
	argTypes={{
		dataset: { control: "inline-radio", options: datasetOptions.map(({ value }) => value) }
	} as never}
>
	{#snippet template(args, context)}
		{@const name = ((args as { dataset?: BlobHeaderDatasetName }).dataset ??
			"worst") as BlobHeaderDatasetName}
		{#key name}
			<BlobHeader {...blobHeaderDatasets[name]} />
		{/key}
		<DatasetToggle storyId={context.id} arg="dataset" value={name} options={datasetOptions} />
	{/snippet}
</Story>
