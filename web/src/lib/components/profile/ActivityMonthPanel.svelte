<script lang="ts">
	import { tick, type Component, type Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { SvelteDate } from "svelte/reactivity";
	import { resolve } from "$app/paths";
	import BookPlus from "$icon/book-plus";
	import ChevronDown from "$icon/chevron-down";
	import CircleDot from "$icon/circle-dot";
	import GitCommit from "$icon/git-commit-horizontal";
	import GitFork from "$icon/git-fork";
	import GitPullRequest from "$icon/git-pull-request";
	import Plus from "$icon/plus";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import ActivityRepoTags from "#lib/components/profile/ActivityRepoTags.svelte";
	import ActivityTicket from "#lib/components/profile/ActivityTicket.svelte";
	import { pluralize } from "#lib/format.ts";
	import { CROSSFADE_DURATION, CROSSFADE_EASING } from "#lib/motion/spring.ts";
	import {
		groupByRepo,
		repoPath,
		type ActivityMetric
	} from "#lib/components/profile/profileActivityChart.ts";
	import type {
		ActivityRepo,
		ActivityRepoRef,
		ProfileActivityMonth
	} from "#lib/components/profile/types.ts";

	type Icon = Component<SvelteHTMLElements["svg"]>;

	let {
		month,
		open,
		id,
		focus = null
	}: {
		month: ProfileActivityMonth | null;
		open: boolean;
		id: string;
		focus?: { metric: ActivityMetric } | null;
	} = $props();

	const SLIDE_DISTANCE = 12;
	const SLIDE_DURATION = 200;

	const TICKET_PREVIEW = 5;

	let expanded = $state<Partial<Record<ActivityMetric, boolean>>>({});
	let showAll = $state<Record<string, boolean>>({});
	let region = $state<HTMLElement>();
	let previous: number | null = null;

	const reduceMotion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

	$effect(() => {
		if (!focus) return;
		const { metric } = focus;
		expanded = { [metric]: true };
		tick().then(async () => {
			const row = document.getElementById(`${id}-${metric}-row`);
			if (!region || !row) return;
			await Promise.allSettled(
				region.getAnimations({ subtree: true }).map((animation) => animation.finished)
			);
			row.scrollIntoView({ block: "nearest", behavior: reduceMotion() ? "auto" : "smooth" });
		});
	});

	const slideIn =
		(monthsAgo: number): Attachment<HTMLElement> =>
		(node) => {
			if (previous !== null && previous !== monthsAgo) {
				const offset = reduceMotion()
					? 0
					: (monthsAgo < previous ? 1 : -1) * SLIDE_DISTANCE;
				node.animate(
					[
						{ opacity: 0, translate: `${offset}px 0` },
						{ opacity: 1, translate: "0 0" }
					],
					{
						duration: SLIDE_DURATION,
						easing: getComputedStyle(node).getPropertyValue("--ease-out-strong")
					}
				);
			}
			previous = monthsAgo;
		};

	const title = (monthsAgo: number) => {
		const date = new SvelteDate();
		date.setUTCDate(1);
		date.setUTCMonth(date.getUTCMonth() - monthsAgo);
		return new Intl.DateTimeFormat("en", {
			month: "long",
			year: "numeric",
			timeZone: "UTC"
		}).format(date);
	};

	const repoHref = (repo: ActivityRepoRef) => resolve(repoPath(repo) as "/");

	const tickets = $derived(
		month
			? ([
					{
						key: "issues",
						icon: CircleDot,
						count: pluralize(month.issues.length, "issue", "issues"),
						groups: groupByRepo(month.issues)
					},
					{
						key: "pulls",
						icon: GitPullRequest,
						count: pluralize(month.pulls.length, "pull request", "pull requests"),
						groups: groupByRepo(month.pulls)
					}
				] as const)
			: []
	);
</script>

{#snippet repoLabel(repo: ActivityRepoRef)}
	<Avatar did={repo.ownerDid} handle={repo.ownerHandle} size="mini" />
	<span class="truncate">{repo.ownerHandle}/{repo.name}</span>
{/snippet}

{#snippet repoTag(entry: { repo: ActivityRepoRef; count: number })}
	<span
		class="flex min-w-0 items-center gap-1.5 px-2xs py-3xs typography-paragraph-small text-foreground-default"
	>
		{@render repoLabel(entry.repo)}
		<span class="text-foreground-muted tabular-nums">{entry.count}</span>
	</span>
{/snippet}

{#snippet repoTags(entries: { repo: ActivityRepoRef; count: number }[])}
	<ActivityRepoTags items={entries} key={(entry) => repoPath(entry.repo)} tag={repoTag} />
{/snippet}

{#snippet repoTerm(repo: ActivityRepoRef, index: number)}
	{#if index > 0}
		<Separator class="col-span-full" />
	{/if}
	<Button
		variant="ghost"
		size="small"
		href={repoHref(repo)}
		class="max-w-full min-w-0 justify-start self-start justify-self-start text-foreground-default"
		title={`${repo.ownerHandle}/${repo.name}`}
	>
		{@render repoLabel(repo)}
	</Button>
{/snippet}

{#snippet repoTitle(repo: ActivityRepoRef)}
	<Button
		variant="ghost"
		size="small"
		href={repoHref(repo)}
		class="max-w-full min-w-0 justify-start text-foreground-default"
	>
		{@render repoLabel(repo)}
	</Button>
{/snippet}

{#snippet row(
	key: ActivityMetric,
	icon: Icon,
	label: string,
	enabled: boolean,
	header: Snippet,
	body: Snippet
)}
	{@const RowIcon = icon}
	{@const rowOpen = Boolean(expanded[key])}
	{#if enabled}
		<div
			id={`${id}-${key}-row`}
			class="scroll-my-sm rounded-md border border-border-default bg-background-default typography-paragraph-regular"
		>
			<div
				class="relative grid min-h-10 w-full grid-cols-[auto_minmax(0,1fr)_auto] items-start gap-sm rounded-[calc(var(--radius-md)-1px)] px-sm py-1.5 transition-[background-color] duration-150 has-[>button:hover]:bg-background-subtle {rowOpen
					? 'rounded-b-none'
					: ''}"
			>
				<button
					type="button"
					class="flex min-h-7 shrink-0 cursor-pointer items-center gap-xs text-start font-medium text-foreground-default after:absolute after:inset-0 after:content-['']"
					aria-expanded={rowOpen}
					aria-controls={`${id}-${key}`}
					onclick={() => (expanded[key] = !expanded[key])}
				>
					<RowIcon class="size-4" aria-hidden="true" />
					{label}
				</button>
				{@render header()}
				<ChevronDown
					class="pointer-events-none size-3.5 shrink-0 self-center text-foreground-muted transition-transform duration-150 motion-reduce:transition-none {rowOpen
						? '-rotate-180'
						: ''}"
					aria-hidden="true"
				/>
			</div>
			<div
				id={`${id}-${key}`}
				inert={!rowOpen}
				style:transition-duration="{CROSSFADE_DURATION}ms"
				style:transition-timing-function={CROSSFADE_EASING}
				class="grid transition-[grid-template-rows] motion-reduce:transition-none {rowOpen
					? 'grid-rows-[1fr]'
					: 'grid-rows-[0fr]'}"
			>
				<div class="min-h-0 overflow-hidden">
					{#if expanded[key] !== undefined}
						<div class="@container border-t border-border-default p-sm">
							{@render body()}
						</div>
					{/if}
				</div>
			</div>
		</div>
	{/if}
{/snippet}

<div
	{id}
	bind:this={region}
	role="region"
	aria-label={month ? `Activity in ${title(month.monthsAgo)}` : undefined}
	inert={!open}
	class="grid transition-[grid-template-rows,opacity] duration-250 ease-out-strong motion-reduce:transition-opacity {open
		? 'grid-rows-[1fr] opacity-100'
		: 'grid-rows-[0fr] opacity-0'}"
>
	<div class="min-h-0 overflow-hidden">
		{#if month}
			{@const current = month}
			<div
				{@attach slideIn(current.monthsAgo)}
				class="space-y-xs rounded-b-md border border-t-0 border-border-default bg-background-inset p-sm"
			>
				{#snippet commitsHeader()}
					{@render repoTags(
						current.commitRepos.map((entry) => ({
							repo: entry.repo,
							count: entry.commits
						}))
					)}
				{/snippet}
				{#snippet commitsBody()}
					<div
						class="grid grid-cols-[repeat(auto-fill,minmax(min(100%,16rem),1fr))] gap-x-sm gap-y-2xs"
					>
						{#each current.commitRepos as entry (repoPath(entry.repo))}
							<Button
								variant="ghost"
								size="small"
								href={repoHref(entry.repo)}
								title={`${entry.repo.ownerHandle}/${entry.repo.name}`}
								class="min-w-0 text-foreground-default [--btn-press:0.995] *:w-full *:justify-start"
							>
								{@render repoLabel(entry.repo)}
								<span
									class="ms-auto shrink-0 ps-xs text-foreground-muted tabular-nums"
								>
									{entry.commits}
								</span>
							</Button>
						{/each}
					</div>
				{/snippet}
				{@render row(
					"commits",
					GitCommit,
					pluralize(current.commits, "commit", "commits"),
					current.commits > 0,
					commitsHeader,
					commitsBody
				)}

				{#each tickets as ticketRow (ticketRow.key)}
					{#snippet ticketsHeader()}
						{@render repoTags(
							ticketRow.groups.map((group) => ({
								repo: group.repo,
								count: group.items.length
							}))
						)}
					{/snippet}
					{#snippet ticketsBody()}
						<div
							class="grid grid-cols-1 gap-sm @compact:grid-cols-[minmax(0,10rem)_minmax(0,1fr)]"
						>
							{#each ticketRow.groups as group, index (repoPath(group.repo))}
								{@const groupKey = `${current.monthsAgo}:${ticketRow.key}:${repoPath(group.repo)}`}
								{@const visibleItems = showAll[groupKey]
									? group.items
									: group.items.slice(0, TICKET_PREVIEW)}
								{@render repoTerm(group.repo, index)}
								<div class="flex min-w-0 flex-col gap-xs">
									{#each visibleItems as ticket (ticket.uri)}
										<ActivityTicket {ticket} kind={ticketRow.key} />
									{/each}
									{#if visibleItems.length < group.items.length}
										<Button
											variant="ghost"
											size="small"
											class="self-start text-foreground-muted"
											onclick={() => (showAll[groupKey] = true)}
										>
											Show {group.items.length - visibleItems.length} more
										</Button>
									{/if}
								</div>
							{/each}
						</div>
					{/snippet}
					{@render row(
						ticketRow.key,
						ticketRow.icon,
						ticketRow.count,
						ticketRow.groups.length > 0,
						ticketsHeader,
						ticketsBody
					)}
				{/each}

				{#snippet newRepoTag(repo: ActivityRepo)}
					{@const RepoIcon = repo.forked ? GitFork : Plus}
					<span
						class="flex min-w-0 items-center gap-1.5 px-2xs py-3xs typography-paragraph-small text-foreground-default"
					>
						<RepoIcon
							class="size-3 shrink-0 text-foreground-subtle"
							aria-hidden="true"
						/>
						<span class="truncate">{repo.ownerHandle}/{repo.name}</span>
					</span>
				{/snippet}
				{#snippet reposHeader()}
					<ActivityRepoTags items={current.repos} key={repoPath} tag={newRepoTag} />
				{/snippet}
				{#snippet reposBody()}
					<div
						class="grid grid-cols-[max-content_minmax(0,1fr)] items-center gap-x-xs gap-y-sm typography-paragraph-small"
					>
						{#each current.repos as repo, index (repoPath(repo))}
							{#if index > 0}
								<Separator class="col-span-full" />
							{/if}
							<Tag
								color="inset"
								icon={repo.forked ? GitFork : Plus}
								class="justify-self-start"
							>
								{repo.forked ? "Forked" : "Created"}
							</Tag>
							<div class="flex min-w-0 flex-wrap items-center gap-xs">
								{#if repo.forkedFrom}
									{@render repoTitle(repo.forkedFrom)}
									<span class="text-foreground-muted">into</span>
								{/if}
								{@render repoTitle(repo)}
								<TimeAgo
									value={repo.createdAt}
									class="ms-auto shrink-0 ps-sm whitespace-nowrap text-foreground-muted tabular-nums"
								/>
							</div>
						{/each}
					</div>
				{/snippet}
				{@render row(
					"repos",
					BookPlus,
					pluralize(current.repos.length, "new repository", "new repositories"),
					current.repos.length > 0,
					reposHeader,
					reposBody
				)}
			</div>
		{/if}
	</div>
</div>
