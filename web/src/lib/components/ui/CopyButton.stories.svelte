<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import { Check as CheckNode, Copy as CopyNode } from "lucide";
	import CopyButton from "./CopyButton.svelte";
	import MorphIcon from "./MorphIcon.svelte";

	const SHA = "013b7330f0a2a7f4d0d1d6f4c9d51d1f3a0e1b2c";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "userEvent">;

	const stubClipboard = (writeText: (text: string) => Promise<void>) => {
		Object.defineProperty(navigator, "clipboard", {
			value: { writeText },
			configurable: true
		});
	};

	const copies = async ({ canvas, userEvent }: PlayContext) => {
		const written: string[] = [];
		stubClipboard(async (text) => void written.push(text));
		await userEvent.click(canvas.getByRole("button", { name: "Copy SHA" }));
		await expect(written).toEqual([SHA]);
		await expect(canvas.getByRole("status")).toHaveTextContent("Copied");
	};

	const reportsFailure = async ({ canvas, userEvent }: PlayContext) => {
		stubClipboard(() => Promise.reject(new Error("denied")));
		await userEvent.click(canvas.getByRole("button", { name: "Copy SHA" }));
		await expect(canvas.getByRole("status")).toHaveTextContent("Failed");
	};

	const { Story } = defineMeta({
		title: "UI/CopyButton",
		component: CopyButton,
		tags: ["autodocs"],
		argTypes: {
			morph: { control: "boolean" },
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
			morph: false,
			variant: "ghost",
			size: "small",
			disabled: false,
			timeout: 2000
		}
	});
</script>

<script lang="ts">
	let checked = $state<Record<string, boolean>>({});
</script>

<Story name="Default" />

<Story name="With label" args={{ showLabel: true, variant: "default" }} />

<Story name="Copies" args={{ showLabel: true, variant: "default" }} play={copies} />

<Story name="Failure" args={{ showLabel: true, variant: "default" }} play={reportsFailure} />

<Story name="Disabled" args={{ showLabel: true, variant: "default", disabled: true }} />

<Story name="Sizes">
	<div class="flex items-center gap-3">
		<CopyButton value={SHA} size="mini" showLabel variant="default" />
		<CopyButton value={SHA} size="small" showLabel variant="default" />
		<CopyButton value={SHA} size="regular" showLabel variant="default" />
		<CopyButton value={SHA} size="large" showLabel variant="default" />
	</div>
</Story>

<Story name="Variants">
	<div class="flex items-center gap-3">
		<CopyButton value={SHA} showLabel variant="default" />
		<CopyButton value={SHA} showLabel variant="primary" />
		<CopyButton value={SHA} showLabel variant="ghost" />
		<CopyButton value={SHA} showLabel variant="danger" />
	</div>
</Story>

<Story name="In a row">
	<div class="flex w-96 items-center gap-2 rounded-sm border border-border-default p-1 pl-3">
		<code class="min-w-0 flex-1 truncate typography-monospace-small text-foreground-muted">
			{SHA}
		</code>
		<CopyButton value={SHA} label="Copy SHA" showLabel />
	</div>
</Story>

<!-- the A/B for the icon swap: three layered faces crossfading, against one path
     morphing between them. click both, then pick. -->
<Story name="Crossfade vs morph">
	<div class="flex flex-col gap-4">
		<div class="flex items-center gap-3">
			<span class="w-24 typography-paragraph-small text-foreground-muted">Crossfade</span>
			<CopyButton value={SHA} showLabel variant="default" />
			<CopyButton value={SHA} variant="default" />
			<CopyButton value={SHA} size="large" showLabel variant="default" />
		</div>
		<div class="flex items-center gap-3">
			<span class="w-24 typography-paragraph-small text-foreground-muted">Morph</span>
			<CopyButton value={SHA} morph showLabel variant="default" />
			<CopyButton value={SHA} morph variant="default" />
			<CopyButton value={SHA} morph size="large" showLabel variant="default" />
		</div>
	</div>
</Story>

<!-- the presets side by side on the same pair, since the spring is the part a
     wrapper default locks in. click any icon to send it the other way. -->
<Story name="Morph springs">
	{@const presets = [
		["smooth", "\u03b6 1.00 \u2014 no overshoot"],
		["snappy", "\u03b6 0.73 \u2014 fast, slight overshoot"],
		["bouncy", "\u03b6 0.40 \u2014 playful"]
	] as const}
	<div class="flex flex-col gap-4">
		{#each presets as [preset, note] (preset)}
			<div class="flex items-center gap-3">
				<button
					type="button"
					class="cursor-pointer rounded-sm border border-border-default p-2"
					onclick={() => (checked[preset] = !checked[preset])}
					aria-label={`Toggle the ${preset} morph`}
				>
					<MorphIcon
						icon={checked[preset] ? CheckNode : CopyNode}
						spring={preset}
						class="size-6"
					/>
				</button>
				<span class="typography-paragraph-small text-foreground-muted">
					{preset} — {note}
				</span>
			</div>
		{/each}
	</div>
</Story>
