<script lang="ts">
	import { resolve } from "$app/paths";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import type { BranchSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		branches: BranchSummary[];
	}

	let { ownerHandle, repoName, branches }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
</script>

<div class="flex flex-col gap-2xs">
	{#each branches as branch (branch.name)}
		<div
			class="group relative flex min-h-8 items-center overflow-hidden rounded-md px-1.5 py-2xs hover:bg-background-subtle"
		>
			<div class="flex min-w-0 flex-1 items-center gap-xs">
				<a
					href={resolve(`${base}/tree/${encodeURIComponent(branch.name)}` as "/")}
					class="truncate text-foreground-default no-underline after:absolute after:inset-0 hover:no-underline"
				>
					{branch.name}
				</a>
				{#if branch.when}
					<Separator variant="dot" class="shrink-0 text-foreground-subtle!" />
					<TimeAgo
						value={branch.when}
						class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted group-hover:text-foreground-default"
					/>
				{/if}
				{#if branch.isDefault}
					<Tag color="inset" class="shrink-0">Default</Tag>
				{/if}
			</div>
		</div>
	{/each}
</div>
