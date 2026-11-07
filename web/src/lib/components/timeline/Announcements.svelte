<script lang="ts">
	import Megaphone from "$icon/megaphone";
	import MegaphoneOff from "$icon/megaphone-off";
	import { formatCalendarDate } from "#lib/format.ts";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import PreviewCard from "#lib/components/timeline/PreviewCard.svelte";
	import PreviewEmpty from "#lib/components/timeline/PreviewEmpty.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import { safeHref } from "#lib/safeHref.ts";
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
				{@const href = safeHref(post.url)}
				{#if href}
					<div
						class={clickableRow({
							hover: "none",
							class: "flex flex-col gap-3xs overflow-hidden rounded-[calc(var(--radius-md)-1px-var(--spacing-2xs))] p-sm typography-paragraph-small hover:bg-background-canvas dark:hover:bg-background-inset"
						})}
						{@attach rowLink}
					>
						<span class="truncate text-foreground-subtle"
							>{formatCalendarDate(post.date)}</span
						>
						<RowLink {href} class="truncate typography-paragraph-regular">
							{post.title}
						</RowLink>
						{#if post.subtitle}
							<span class="line-clamp-1 text-foreground-subtle">{post.subtitle}</span>
						{/if}
					</div>
				{/if}
			{/each}
		</div>
	{:else}
		<PreviewEmpty icon={MegaphoneOff}>
			<EmptyState size="inline" message="No announcements yet." class="justify-center" />
		</PreviewEmpty>
	{/if}
{/snippet}
