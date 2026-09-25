<script lang="ts">
	import { resolve } from "$app/paths";
	import Star from "$icon/star";
	import { formatCount } from "$lib/format";
	import { repoKey, type RepoCardData } from "$lib/components/profile/types";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";

	let { repos }: { repos: RepoCardData[] } = $props();
</script>

{#if repos.length > 0}
	<div class="divide-y divide-border-default rounded-b bg-background-default">
		{#each repos as repo (repoKey(repo))}
			<a
				href={resolve(`/${repo.ownerHandle}/${repo.name}` as "/")}
				class="grid grid-cols-[3.5rem_minmax(0,1fr)] gap-x-md pl-xs pr-lg py-sm no-underline hover:bg-background-subtle hover:no-underline"
			>
				<span
					class="flex items-center justify-end gap-2xs self-start mt-3xs typography-paragraph-small text-foreground-muted tabular-nums"
				>
					<Star class="size-sm shrink-0" aria-hidden="true" />
					{formatCount(repo.stars ?? 0)}
				</span>
				<span class="min-w-0 flex flex-col gap-2xs">
					<span class="block truncate font-medium text-foreground-default">
						{repo.ownerHandle}/{repo.name}
					</span>
					{#if repo.description}
						<span
							class="line-clamp-1 block typography-paragraph-small text-foreground-muted"
						>
							{repo.description}
						</span>
					{/if}
				</span>
			</a>
		{/each}
	</div>
{:else}
	<EmptyState
		size="inline"
		message="No trending repositories this week"
		class="justify-center rounded-b bg-background-canvas p-xl"
	/>
{/if}
