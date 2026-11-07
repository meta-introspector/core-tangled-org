<script lang="ts">
	import { resolve } from "$app/paths";
	import Check from "$icon/check";
	import ChevronsUpDown from "$icon/chevrons-up-down";
	import GitCompare from "$icon/git-compare";
	import Search from "$icon/search";
	import SearchCode from "$icon/search-code";
	import Button from "#lib/components/ui/Button.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownGroup from "#lib/components/ui/DropdownGroup.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import Input from "#lib/components/ui/Input.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		current: string;
		branches: string[];
		tags: string[];
		defaultBranch: string;
		search?: boolean;
	}

	let {
		ownerHandle,
		repoName,
		current,
		branches,
		tags,
		defaultBranch,
		search = false
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const treeHref = (ref: string) => resolve(`${base}/tree/${encodeURIComponent(ref)}` as "/");

	let query = $state("");
	let filterInput = $state<HTMLInputElement>();
	let menu = $state<HTMLElement>();

	const matches = (ref: string) => ref.toLowerCase().includes(query.trim().toLowerCase());
	const shownBranches = $derived(branches.filter(matches));
	const shownTags = $derived(tags.filter(matches));

	// the menu focuses its first item on open; the filter takes focus right after, so
	// typing narrows the list and the arrow keys still walk into it
	const onOpenChange = (open: boolean) => {
		query = "";
		if (open) setTimeout(() => filterInput?.focus({ preventScroll: true }));
	};

	// enter follows the first match, the same link a click on it would follow
	const onFilterKeydown = (event: KeyboardEvent) => {
		if (event.key !== "Enter") return;
		event.preventDefault();
		menu?.querySelector<HTMLAnchorElement>("a[role=menuitem]")?.click();
	};
</script>

{#snippet refItem(ref: string, hint?: string)}
	<DropdownItem href={treeHref(ref)} title={ref} class="[&>span]:w-full">
		<span class="flex w-full min-w-0 items-center gap-xs">
			{#if ref === current}
				<Check class="size-3.5 shrink-0" aria-hidden="true" />
				<span class="sr-only">Current:</span>
			{:else}
				<span class="size-3.5 shrink-0" aria-hidden="true"></span>
			{/if}
			<span class="min-w-0 flex-1 truncate">{ref}</span>
			{#if hint}
				<span class="shrink-0 text-foreground-subtle">{hint}</span>
			{/if}
		</span>
	</DropdownItem>
{/snippet}

<div class="flex w-full min-w-0 items-stretch gap-xs md:w-auto md:flex-1">
	<div class="min-w-0 flex-1 sm:max-w-64">
		<!-- every ref is a link, so it can open in a new tab; the current one comes from the url -->
		<Dropdown
			variant="button"
			label="Switch branch or tag"
			class="w-full"
			triggerClass="w-full md:min-w-48 [&>span]:w-full"
			menuClass="hidden w-80 flex-col p-none open:flex"
			{onOpenChange}
		>
			{#snippet trigger()}
				<span class="min-w-0 flex-1 truncate text-left">{current}</span>
				<ChevronsUpDown
					class="size-3.5 shrink-0 text-foreground-subtle"
					aria-hidden="true"
				/>
			{/snippet}
			<div bind:this={menu} class="contents">
				<div class="shrink-0 border-b border-border-default p-xs">
					<Input
						bind:element={filterInput}
						bind:value={query}
						type="text"
						placeholder="Find a branch or tag…"
						aria-label="Filter branches and tags"
						iconLeft={Search}
						autocomplete="off"
						spellcheck="false"
						onkeydown={onFilterKeydown}
					/>
				</div>
				<div class="max-h-80 min-h-0 overflow-y-auto overscroll-contain p-2xs">
					{#if shownBranches.length === 0 && shownTags.length === 0}
						<p class="px-xs py-xl text-center text-foreground-muted">
							No branch or tag matches
						</p>
					{:else}
						{#if shownBranches.length > 0}
							<DropdownGroup label="Branches">
								{#each shownBranches as branch (branch)}
									{@render refItem(
										branch,
										branch === defaultBranch ? "default" : undefined
									)}
								{/each}
							</DropdownGroup>
						{/if}
						{#if shownTags.length > 0}
							<DropdownGroup label="Tags">
								{#each shownTags as tag (tag)}
									{@render refItem(tag)}
								{/each}
							</DropdownGroup>
						{:else if tags.length === 0 && query.trim() === ""}
							<DropdownGroup label="Tags">
								<p class="px-xs py-1.5 text-foreground-disabled">No tags found</p>
							</DropdownGroup>
						{/if}
					{/if}
				</div>
				<div
					class="flex shrink-0 items-center gap-xs border-t border-border-default px-xs py-1.5"
				>
					<Button variant="ghost" size="small" href={resolve(`${base}/branches` as "/")}
						>View all branches</Button
					>
					<Button variant="ghost" size="small" href={resolve(`${base}/tags` as "/")}
						>View all tags</Button
					>
				</div>
			</div>
		</Dropdown>
	</div>
	<Button
		href={resolve(`${base}/compare?base=${encodeURIComponent(current)}` as "/")}
		icon={GitCompare}
		title="Compare branches or tags"
		aria-label="Compare branches or tags"
		class="text-foreground-muted"
	/>
	{#if search}
		<Button
			href={resolve(`${base}/search` as "/")}
			icon={SearchCode}
			title="Search this repository"
			aria-label="Search this repository"
			class="text-foreground-muted md:hidden"
		/>
	{/if}
</div>
