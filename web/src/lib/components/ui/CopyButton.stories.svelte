<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import { stubClipboard } from "#storybook/clipboard.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const SHA = "013b7330f0a2a7f4d0d1d6f4c9d51d1f3a0e1b2c";

	const copies = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		const written: string[] = [];
		stubClipboard(async (text) => void written.push(text));
		await userEvent.click(canvas.getByRole("button", { name: "Copy SHA" }));
		await expect(written).toEqual([SHA]);
		await expect(canvas.getByRole("status")).toHaveTextContent("Copied");
	};

	const reportsFailure = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		stubClipboard(() => Promise.reject(new Error("denied")));
		await userEvent.click(canvas.getByRole("button", { name: "Copy SHA" }));
		await expect(canvas.getByRole("status")).toHaveTextContent("Failed");
	};

	const { Story } = defineMeta({
		title: "UI/CopyButton",
		component: CopyButton,
		tags: ["autodocs"],
		argTypes: {
			variant: {
				control: "inline-radio",
				options: ["default", "primary", "ghost", "danger", "success", "warning"]
			},
			size: { control: "inline-radio", options: ["mini", "small", "regular", "large"] },
			showLabel: { control: "boolean" },
			disabled: { control: "boolean" },
			timeout: { control: "number" }
		},
		args: {
			value: SHA,
			label: "Copy SHA",
			showLabel: false,
			variant: "ghost",
			size: "small",
			disabled: false,
			timeout: 2000
		}
	});
</script>

<Story name="Default" />

<Story name="Copies" args={{ showLabel: true, variant: "default" }} play={copies} />

<Story name="Failure" args={{ showLabel: true, variant: "default" }} play={reportsFailure} />

<Story name="Disabled" args={{ showLabel: true, variant: "default", disabled: true }} />

<Story name="Sizes" asChild>
	<div class="flex items-center gap-sm">
		<CopyButton value={SHA} label="Copy SHA" size="mini" showLabel variant="default" />
		<CopyButton value={SHA} label="Copy SHA" size="small" showLabel variant="default" />
		<CopyButton value={SHA} label="Copy SHA" size="regular" showLabel variant="default" />
		<CopyButton value={SHA} label="Copy SHA" size="large" showLabel variant="default" />
	</div>
</Story>

<Story name="Variants" asChild>
	<div class="flex items-center gap-sm">
		<CopyButton value={SHA} label="Copy SHA" showLabel variant="default" />
		<CopyButton value={SHA} label="Copy SHA" showLabel variant="primary" />
		<CopyButton value={SHA} label="Copy SHA" showLabel variant="ghost" />
		<CopyButton value={SHA} label="Copy SHA" showLabel variant="danger" />
	</div>
</Story>

<Story name="In a row" asChild>
	<div class="flex w-96 items-center gap-xs rounded-md border border-border-default p-2xs pl-sm">
		<code class="min-w-0 flex-1 truncate typography-monospace-small text-foreground-muted">
			{SHA}
		</code>
		<CopyButton value={SHA} label="Copy SHA" showLabel />
	</div>
</Story>
