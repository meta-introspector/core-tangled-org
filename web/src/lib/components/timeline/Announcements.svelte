<script lang="ts">
	import Megaphone from "$icon/megaphone";
	import MegaphoneOff from "$icon/megaphone-off";
	import { formatCalendarDate } from "#lib/format.ts";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import PreviewCard from "#lib/components/timeline/PreviewCard.svelte";
	import PreviewEmpty from "#lib/components/timeline/PreviewEmpty.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import type { BlogPost } from "#lib/components/timeline/types.ts";

	let { posts = [] }: { posts?: BlogPost[] | Promise<BlogPost[]> } = $props();
</script>

<PreviewCard title="Announcements" icon={Megaphone}>
	<div class="flex min-h-32 flex-col">
		{#if posts instanceof Promise}
			<Pending>
				{@render list(await posts)}
			</Pending>
		{:else}
			{@render list(posts)}
		{/if}
	</div>
</PreviewCard>

{#snippet list(posts: BlogPost[])}
	{#if posts.length > 0}
		<div class="flex flex-col p-2xs">
			{#each posts as post (post.url)}
				<a
					href={post.url}
					rel="external"
					class="flex flex-col gap-3xs overflow-hidden rounded-[calc(var(--radius-md)-1px-var(--spacing-2xs))] p-sm typography-paragraph-small no-underline hover:bg-background-canvas hover:no-underline dark:hover:bg-background-inset"
				>
					<span class="truncate text-foreground-subtle"
						>{formatCalendarDate(post.date)}</span
					>
					<span class="truncate typography-paragraph-regular text-foreground-default"
						>{post.title}</span
					>
					{#if post.subtitle}
						<span class="line-clamp-1 text-foreground-subtle">{post.subtitle}</span>
					{/if}
				</a>
			{/each}
		</div>
	{:else}
		<PreviewEmpty icon={MegaphoneOff}>
			<EmptyState size="inline" message="No announcements yet." class="justify-center" />
		</PreviewEmpty>
	{/if}
{/snippet}
