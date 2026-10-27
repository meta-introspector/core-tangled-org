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

<div class="flex flex-col gap-2xs">
	{#each tags as tag, index (tag.name)}
		<div
			class="group relative flex flex-col gap-3xs rounded-md px-1.5 py-xs hover:bg-background-subtle"
		>
			<div class="flex items-center">
				<a
					href={resolve(`${base}/tags/${encodeURIComponent(tag.name)}` as "/")}
					class="truncate text-foreground-default no-underline after:absolute after:inset-0 hover:no-underline"
				>
					{tag.name}
				</a>
			</div>
			{#if tag.when || index === 0}
				<div class="flex items-center gap-xs">
					{#if tag.when}
						<TimeAgo
							value={tag.when}
							class="typography-paragraph-regular text-foreground-muted group-hover:text-foreground-default"
						/>
					{/if}
					{#if index === 0}
						<Tag color="inset">Latest</Tag>
					{/if}
				</div>
			{/if}
		</div>
	{/each}
</div>
