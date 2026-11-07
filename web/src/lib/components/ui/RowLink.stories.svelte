<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn } from "storybook/test";
	import type { ResolvedPathname } from "$app/types";
	import Button from "#lib/components/ui/Button.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const followed = fn();
	const starred = fn();

	const reset = () => {
		followed.mockClear();
		starred.mockClear();
		getSelection()?.removeAllRanges();
	};

	const bodyFollowsTitle = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		reset();
		await userEvent.click(canvas.getByText("Opened by alice.tngl.sh"));
		await expect(followed).toHaveBeenCalledTimes(1);
	};

	const controlsKeepTheirClick = async ({
		canvas,
		userEvent
	}: PlayContext<"canvas" | "userEvent">) => {
		reset();
		await userEvent.click(canvas.getByRole("button", { name: "Star" }));
		await expect(starred).toHaveBeenCalledTimes(1);
		await expect(followed).not.toHaveBeenCalled();
	};

	const selectingDoesNotNavigate = async ({
		canvas,
		userEvent
	}: PlayContext<"canvas" | "userEvent">) => {
		reset();
		const meta = canvas.getByText("Opened by alice.tngl.sh");
		// drag across the words, the way a reader selects them
		await userEvent.pointer([
			{ keys: "[MouseLeft>]", target: meta, offset: 10 },
			{ target: meta, offset: 23 },
			{ keys: "[/MouseLeft]", target: meta, offset: 23 }
		]);
		await expect(getSelection()?.toString()).toContain("alice.tngl.sh");
		await expect(followed).not.toHaveBeenCalled();
	};

	const { Story } = defineMeta({
		title: "UI/RowLink",
		tags: ["autodocs"]
	});
</script>

<Story name="Row" asChild>
	<div class="flex max-w-xl flex-col divide-y divide-border-default rounded-md edge-ring">
		{#each [1, 2] as n (n)}
			<div class={clickableRow({ class: "flex items-center gap-sm p-sm" })} {@attach rowLink}>
				<div class="flex min-w-0 flex-1 flex-col gap-2xs">
					<RowLink
						href={"#issue" as ResolvedPathname}
						onclick={(event) => {
							event.preventDefault();
							followed();
						}}>Fix the flaky knot test #{n}</RowLink
					>
					<span class="typography-paragraph-small text-foreground-muted"
						>Opened by alice.tngl.sh</span
					>
				</div>
				<Button size="small" onclick={() => starred()}>Star</Button>
			</div>
		{/each}
	</div>
</Story>

<Story name="Body follows the title" asChild play={bodyFollowsTitle}>
	{@render row()}
</Story>

<Story name="Controls keep their click" asChild play={controlsKeepTheirClick}>
	{@render row()}
</Story>

<Story name="Selecting text does not navigate" asChild play={selectingDoesNotNavigate}>
	{@render row()}
</Story>

{#snippet row()}
	<div
		class={clickableRow({
			class: "flex max-w-xl items-center gap-sm rounded-md p-sm edge-ring"
		})}
		{@attach rowLink}
	>
		<div class="flex min-w-0 flex-1 flex-col gap-2xs">
			<RowLink
				href={"#issue" as ResolvedPathname}
				onclick={(event) => {
					event.preventDefault();
					followed();
				}}>Fix the flaky knot test</RowLink
			>
			<span class="typography-paragraph-small text-foreground-muted"
				>Opened by alice.tngl.sh</span
			>
		</div>
		<Button size="small" onclick={() => starred()}>Star</Button>
	</div>
{/snippet}
