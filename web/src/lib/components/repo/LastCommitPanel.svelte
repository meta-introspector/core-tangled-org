<script lang="ts">
	import { resolve } from "$app/paths";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import CommitAuthor from "#lib/components/repo/CommitAuthor.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		commit: CommitSummary;
	}

	let { ownerHandle, repoName, commit }: Props = $props();

	const href = $derived(resolve(`/${ownerHandle}/${repoName}/commit/${commit.hash}` as "/"));
</script>

<div
	class={clickableRow({
		class: "-mx-1.5 -mt-1 mb-xs hidden flex-wrap items-center justify-between gap-xs rounded-md px-1.5 py-1 typography-paragraph-small md:flex"
	})}
	{@attach rowLink}
>
	<div class="flex min-w-0 flex-wrap items-center gap-xs">
		{#if commit.authorHandle || commit.authorName}
			<CommitAuthor
				name={commit.authorName}
				email={commit.authorEmail}
				did={commit.authorDid}
				handle={commit.authorHandle}
			/>
			<Separator variant="dot" class="text-foreground-subtle!" />
		{/if}
		<RowLink {href} class="min-w-0 truncate">
			{commit.subject}
		</RowLink>
		{#if commit.when}
			<Separator variant="dot" class="text-foreground-subtle!" />
			<span class="text-foreground-muted"><TimeAgo value={commit.when} /></span>
		{/if}
	</div>
	<span class="typography-monospace-small text-foreground-muted">{commit.shortHash}</span>
</div>
<Separator class="my-md" />
