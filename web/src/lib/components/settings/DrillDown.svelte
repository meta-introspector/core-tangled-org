<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import ArrowLeft from "$icon/arrow-left";
	import Button from "#lib/components/ui/Button.svelte";
	import { toLines } from "#lib/components/settings/descriptionLines.ts";

	interface Props {
		backLabel: string;
		backHref: string;
		title: string;
		description?: string | string[];
		children: Snippet;
	}

	let { backLabel, backHref, title, description, children }: Props = $props();

	const lines = $derived(toLines(description));
</script>

<div class="flex items-center gap-xs">
	<Button href={resolve(backHref as "/")} variant="ghost" icon={ArrowLeft} class="-ml-2.25">
		{backLabel}
	</Button>
</div>

<div class="flex w-full flex-col gap-md">
	<div class="flex flex-col gap-2xs">
		<h1 data-testid="drillDownTitle" class="typography-paragraph-large text-foreground-default">
			{title}
		</h1>
		{#each lines as line (line)}
			<p
				data-testid="drillDownDescription"
				class="typography-paragraph-regular text-foreground-muted"
			>
				{line}
			</p>
		{/each}
	</div>
	{@render children()}
</div>
