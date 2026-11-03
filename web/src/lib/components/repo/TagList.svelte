<script lang="ts">
	import { resolve } from "$app/paths";
	import Separator from "#lib/components/ui/Separator.svelte";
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

<div class="flex flex-col gap-sm">
	{#each tags as tag, index (tag.name)}
		<div class="flex items-center overflow-hidden px-1.5">
			<div class="flex min-w-0 flex-1 items-center gap-xs">
				<a
					href={resolve(`${base}/tags/${encodeURIComponent(tag.name)}` as "/")}
					class="truncate text-foreground-default no-underline hover:underline"
				>
					{tag.name}
				</a>
				{#if tag.when}
					<Separator variant="dot" class="shrink-0 text-foreground-subtle!" />
					<TimeAgo
						value={tag.when}
						class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted"
					/>
				{/if}
				{#if index === 0}
					<Tag color="inset">Latest</Tag>
				{/if}
			</div>
		</div>
	{/each}
</div>
