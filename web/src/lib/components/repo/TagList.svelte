<script lang="ts">
	import { resolve } from "$app/paths";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { TagSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		tags: TagSummary[];
	}

	let { ownerHandle, repoName, tags }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
</script>

<div class="flex flex-col gap-md py-2xs">
	{#each tags as tag, index (tag.name)}
		<div class="flex flex-col gap-3xs">
			<div class="flex items-center">
				<a
					href={resolve(`${base}/tags/${encodeURIComponent(tag.name)}` as "/")}
					class="truncate no-underline hover:underline"
				>
					{tag.name}
				</a>
			</div>
			{#if tag.when || index === 0}
				<div class="flex items-center gap-xs">
					{#if tag.when}
						<TimeAgo
							value={tag.when}
							class="typography-paragraph-regular text-foreground-muted"
						/>
					{/if}
					{#if index === 0}
						<Tag color="gray" class="typography-monospace-regular">Latest</Tag>
					{/if}
				</div>
			{/if}
		</div>
	{/each}
</div>
