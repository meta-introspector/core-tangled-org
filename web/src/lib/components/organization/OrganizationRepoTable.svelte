<script lang="ts">
	import type { MemberCollaboration } from "#lib/api/orgMembers.ts";
	import {
		LANGUAGE_COLORS,
		LANGUAGE_COLOR_FALLBACK
	} from "#lib/components/repo/languageColors.ts";
	import SelectionTable from "#lib/components/ui/SelectionTable.svelte";

	interface Props {
		repos: readonly MemberCollaboration[];
		selected: string[];
		disabled?: boolean;
	}

	let { repos, selected = $bindable([]), disabled = false }: Props = $props();
</script>

<SelectionTable
	items={repos}
	bind:selected
	key={(repo) => repo.repoDid}
	label={(repo) => repo.name}
	grid="grid grid-cols-[auto_minmax(0,1fr)_2rem] md:grid-cols-[auto_minmax(8rem,1fr)_7rem_minmax(0,1.5fr)_minmax(0,10rem)_2rem]"
	searchSpan="md:col-span-4"
	noun="repositories"
	empty="This organization has no repositories yet."
	{disabled}
>
	{#snippet header()}
		<span>Name</span>
		<span class="hidden md:block">Language</span>
		<span class="hidden md:block">Description</span>
		<span class="hidden md:block">Knot</span>
	{/snippet}
	{#snippet row(repo)}
		<span class="truncate" title={repo.name}>{repo.name}</span>
		<span class="hidden min-w-0 items-center gap-1.5 text-foreground-muted md:flex">
			{#if repo.language}
				<span
					aria-hidden="true"
					class="size-2 shrink-0 rounded-full"
					style="background: {LANGUAGE_COLORS[repo.language] ?? LANGUAGE_COLOR_FALLBACK}"
				></span>
				<span class="truncate" title={repo.language}>{repo.language}</span>
			{/if}
		</span>
		<span class="hidden truncate text-foreground-muted md:block" title={repo.description}>
			{repo.description ?? ""}
		</span>
		<span class="hidden truncate text-foreground-muted md:block" title={repo.knot}>
			{repo.knot}
		</span>
		<span></span>
	{/snippet}
</SelectionTable>
