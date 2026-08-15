<script lang="ts">
	import ArrowRight from "$icon/arrow-right";
	import Ellipsis from "$icon/ellipsis";
	import type { ResolvedPathname } from "$app/types";
	import type { CommitSummary } from "$lib/components/repo/types";

	interface Props {
		commits: CommitSummary[];
		// narrows the diff to one commit (or, in an interdiff, one change)
		hrefFor: (commit: CommitSummary) => ResolvedPathname;
		seeAllHref: ResolvedPathname;
		// true when the whole version is on screen, which marks the first row
		seeAll: boolean;
		// the commit or change the diff is currently narrowed to
		activeCommitId: string;
	}

	let { commits, hrefFor, seeAllHref, seeAll, activeCommitId }: Props = $props();

	// the appview compares (and displays) hashes and change ids at 8 chars
	const short = (id: string) => id.slice(0, 8);
	const isActive = (commit: CommitSummary) =>
		!seeAll &&
		activeCommitId !== "" &&
		(short(activeCommitId) === short(commit.hash) ||
			(commit.changeId !== undefined && activeCommitId === commit.changeId));

	const chip = "rounded-sm bg-background-inset px-1 py-0.5 typography-monospace-small";

	let expanded = $state<Record<string, boolean>>({});
</script>

<div
	class="grid grid-cols-1 divide-y divide-border-default overflow-clip rounded-sm border border-border-default"
>
	<div class="px-2 typography-paragraph-small {seeAll ? 'bg-background-inset' : ''}">
		<div class="relative">
			{#if seeAll}
				<ArrowRight class="absolute top-2.5 left-0 size-4 shrink-0" aria-hidden="true" />
			{/if}
			<div class="ml-6 py-2">
				<a href={seeAllHref} class="no-underline hover:underline">See all changes</a>
			</div>
		</div>
	</div>

	{#each commits as commit (commit.hash)}
		{@const active = isActive(commit)}
		<div class="px-2 typography-paragraph-small {active ? 'bg-background-inset' : ''}">
			<div class="relative">
				{#if active}
					<ArrowRight
						class="absolute top-2.5 left-0 size-4 shrink-0"
						aria-hidden="true"
					/>
				{/if}
				<div class="ml-6 flex flex-wrap items-center gap-1 py-2">
					<code class="{chip} text-foreground-muted">{commit.shortHash}</code>
					{#if commit.changeId}
						<code
							class="{chip} text-foreground-muted"
							title="jj change id: {commit.changeId}"
						>
							{short(commit.changeId)}
						</code>
					{/if}
					<a href={hrefFor(commit)} class="min-w-0 no-underline hover:underline">
						{commit.subject}
					</a>
					{#if commit.body}
						<button
							type="button"
							class="shrink-0 cursor-pointer rounded-sm bg-background-inset px-1 hover:bg-background-muted"
							aria-expanded={expanded[commit.hash] === true}
							aria-label="Toggle commit message"
							onclick={() => (expanded[commit.hash] = !expanded[commit.hash])}
						>
							<Ellipsis class="size-3" aria-hidden="true" />
						</button>
					{/if}
				</div>
			</div>
			{#if commit.body && expanded[commit.hash]}
				<pre
					class="mt-1 mb-2 ml-6 overflow-x-auto typography-monospace-small text-foreground-muted">{commit.body}</pre>
			{/if}
		</div>
	{/each}
</div>
