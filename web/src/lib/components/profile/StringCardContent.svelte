<script lang="ts">
	import { resolve } from "$app/paths";
	import Separator from "$lib/components/ui/Separator.svelte";
	import { compactRelativeTime } from "$lib/format";
	import type { StringCardData } from "$lib/components/profile/types";

	let { entry }: { entry: StringCardData } = $props();
</script>

<div class="flex min-h-24 flex-col gap-1">
	<div class="flex items-center justify-between font-medium text-foreground-default">
		<div class="mr-2 flex min-w-0 flex-1 items-center">
			<a
				href={resolve(`/${entry.ownerHandle}/strings/${entry.rkey}` as "/")}
				class="min-w-0 truncate font-bold text-foreground-default no-underline hover:underline"
			>
				{entry.filename}
			</a>
		</div>
	</div>

	{#if entry.description}
		<p class="line-clamp-2 typography-paragraph-small text-foreground-muted">
			{entry.description}
		</p>
	{/if}

	<div
		class="mt-auto flex flex-wrap items-center gap-1 pt-2 typography-monospace-small text-foreground-subtle"
	>
		<span class="shrink-0">{entry.lines} line{entry.lines === 1 ? "" : "s"}</span>
		<Separator variant="dot" />
		<span>{compactRelativeTime(entry.createdAt)}</span>
	</div>
</div>
