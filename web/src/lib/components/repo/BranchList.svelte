<script lang="ts">
	import { resolve } from "$app/paths";
	import GitCompare from "$icon/git-compare";
	import Button from "#lib/components/ui/Button.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { BranchSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		currentRef: string;
		branches: BranchSummary[];
	}

	let { ownerHandle, repoName, currentRef, branches }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
</script>

<div class="flex flex-col gap-2xs">
	{#each branches as branch (branch.name)}
		<div class="flex min-h-8 items-center justify-between overflow-hidden">
			<div class="flex min-w-0 flex-1 items-center gap-xs">
				<a
					href={resolve(`${base}/tree/${encodeURIComponent(branch.name)}` as "/")}
					class="truncate text-foreground-default no-underline hover:underline"
				>
					{branch.name}
				</a>
				{#if branch.when}
					<Separator variant="dot" class="shrink-0 text-foreground-subtle!" />
					<TimeAgo
						value={branch.when}
						class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted"
					/>
				{/if}
				{#if branch.isDefault}
					<Tag color="gray" class="shrink-0 typography-monospace-regular font-normal"
						>Default</Tag
					>
				{/if}
			</div>
			{#if branch.name !== currentRef}
				<Button
					variant="ghost"
					size="small"
					icon={GitCompare}
					href={resolve(
						`${base}/compare/${encodeURIComponent(currentRef)}...${encodeURIComponent(branch.name)}` as "/"
					)}
					class="ml-xs shrink-0"
					title="Compare branches or tags"
				>
					Compare
				</Button>
			{/if}
		</div>
	{/each}
</div>
