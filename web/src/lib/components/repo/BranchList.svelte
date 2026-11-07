<script lang="ts">
	import { resolve } from "$app/paths";
	import GitCompare from "$icon/git-compare";
	import { comparePath } from "#lib/api/repoCompare.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import type { BranchSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		branches: BranchSummary[];
		currentRef?: string;
	}

	let { ownerHandle, repoName, branches, currentRef }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
</script>

<div class="@container -my-1.5 flex flex-col">
	{#each branches as branch (branch.name)}
		<div
			class={clickableRow({ class: "flex items-center gap-xs rounded-md px-1.5 py-1.5" })}
			{@attach rowLink}
		>
			<div class="flex min-w-0 flex-1 items-center gap-xs">
				<RowLink
					href={resolve(`${base}/tree/${encodeURIComponent(branch.name)}` as "/")}
					class="truncate"
					title={branch.name}
				>
					{branch.name}
				</RowLink>
				{#if branch.when}
					<Separator
						variant="dot"
						class="shrink-0 text-foreground-subtle! @max-[16rem]:hidden"
					/>
					<TimeAgo
						value={branch.when}
						class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted @max-[16rem]:hidden"
					/>
				{/if}
				{#if branch.isDefault}
					<Tag color="inset" class="shrink-0">Default</Tag>
				{/if}
			</div>
			{#if currentRef && branch.name !== currentRef}
				<Button
					data-testid="compareBranch"
					variant="ghost"
					size="small"
					icon={GitCompare}
					class="-my-1 shrink-0"
					href={resolve(comparePath(base, currentRef, branch.name) as "/")}
					aria-label={`Compare ${branch.name} with ${currentRef}`}
					title={`Compare with ${currentRef}`}
				>
					<span class="@max-[16rem]:hidden">Compare</span>
				</Button>
			{/if}
		</div>
	{/each}
</div>
