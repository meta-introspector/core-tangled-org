<script lang="ts">
	import { tick, type Component, type Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { resolve } from "$app/paths";
	import BookPlus from "$icon/book-plus";
	import ChevronRight from "$icon/chevron-right";
	import CircleDot from "$icon/circle-dot";
	import CirclePlus from "$icon/circle-plus";
	import GitCommit from "$icon/git-commit-horizontal";
	import GitFork from "$icon/git-fork";
	import GitPullRequest from "$icon/git-pull-request";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import ActivityTicket from "#lib/components/profile/ActivityTicket.svelte";
	import { formatCount, pluralize } from "#lib/format.ts";
	import { formatMonth } from "#lib/components/profile/activityMonths.ts";
	import { groupByRepo, repoKey, repoPath } from "#lib/components/profile/activityRepos.ts";
	import type { ActivityMetric } from "#lib/components/profile/profileActivityChart.ts";
	import type { ActivityRepoRef, ProfileActivityMonth } from "#lib/components/profile/types.ts";

	type Icon = Component<SvelteHTMLElements["svg"]>;

	let {
		month,
		open,
		id,
		order,
		expanded = $bindable(),
		focus = null,
		sheet,
		onclose
	}: {
		month: ProfileActivityMonth | null;
		open: boolean;
		sheet: boolean;
		onclose: () => void;
		id: string;
		order: ActivityMetric[];
		expanded: Partial<Record<ActivityMetric, boolean>>;
		focus?: { metric: ActivityMetric | null } | null;
	} = $props();

	const SLIDE_DISTANCE = 12;
	const SLIDE_DURATION = 200;

	let region = $state<HTMLElement>();
	let previous: number | null = null;

	const reduceMotion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

	const sectionOf = (metric: ActivityMetric) =>
		document.getElementById(`${id}-${metric}-section`);

	const reveal = async (target: () => HTMLElement | null | undefined) => {
		await tick();
		if (!region) return;
		await Promise.allSettled(
			region.getAnimations({ subtree: true }).map((animation) => animation.finished)
		);
		target()?.scrollIntoView({
			block: "nearest",
			behavior: reduceMotion() ? "auto" : "smooth"
		});
	};

	$effect(() => {
		if (!focus) return;
		const { metric } = focus;
		void reveal(() => (metric ? sectionOf(metric) : sheet ? null : region));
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

	const repoHref = (repo: ActivityRepoRef) => resolve(repoPath(repo) as "/");
	const inRepos = (label: string, count: number) =>
		`${label} in ${pluralize(count, "repository", "repositories")}`;

	type Section = {
		key: ActivityMetric;
		icon: Icon;
		label: string;
		body: Snippet;
	};
</script>

{#snippet repoName(repo: ActivityRepoRef)}
	<Button
		href={repoHref(repo)}
		variant="ghost"
		class="-ml-xs min-h-0 w-fit max-w-[calc(100%+var(--spacing-xs))] justify-start gap-xs px-xs py-2xs"
	>
		<Avatar
			did={repo.ownerDid}
			handle={repo.ownerHandle}
			size="small"
			class="-mx-[calc((--spacing(4.25)-(--spacing(3.5)))/2)] translate-y-px"
		/>
		<span class="truncate">{repo.ownerHandle}/{repo.name}</span>
	</Button>
{/snippet}

{#snippet details(current: ProfileActivityMonth)}
	{@const issueGroups = groupByRepo(current.issues)}
	{@const pullGroups = groupByRepo(current.pulls)}

	{#snippet reposBody()}
		<ul class="flex min-w-0 flex-col gap-sm">
			{#each current.repos as repo (repoKey(repo))}
				<li class="flex min-w-0 flex-col gap-3xs">
					<span class="flex min-w-0 items-center gap-xs">
						{@render repoName(repo)}
						<span class="flex shrink-0 items-center gap-2xs text-foreground-muted">
							{#if repo.forked}
								<GitFork class="size-3.5" aria-hidden="true" />
								Forked
							{:else}
								<CirclePlus class="size-3.5" aria-hidden="true" />
								Created
							{/if}
						</span>
					</span>
					{#if repo.description}
						<p dir="auto" class="wrap-break-word text-foreground-muted">
							{repo.description}
						</p>
					{/if}
				</li>
			{/each}
		</ul>
	{/snippet}

	{#snippet ticketsBody(kind: "issues" | "pulls", groups: typeof issueGroups | typeof pullGroups)}
		<div class="flex min-w-0 flex-col gap-lg">
			{#each groups as group (repoKey(group.repo))}
				<div class="flex min-w-0 flex-col gap-xs">
					{@render repoName(group.repo)}
					<ul class="flex min-w-0 flex-col gap-2xs">
						{#each group.items as ticket (ticket.uri)}
							<li class="flex min-w-0"><ActivityTicket {ticket} {kind} /></li>
						{/each}
					</ul>
				</div>
			{/each}
		</div>
	{/snippet}

	{#snippet pullsBody()}
		{@render ticketsBody("pulls", pullGroups)}
	{/snippet}

	{#snippet issuesBody()}
		{@render ticketsBody("issues", issueGroups)}
	{/snippet}

	{#snippet commitsBody()}
		<div class="flex min-w-0 flex-col gap-lg">
			{#each current.commitRepos as entry (repoKey(entry.repo))}
				<div class="flex min-w-0 flex-col gap-xs">
					<span class="flex min-w-0 items-center gap-xs">
						{@render repoName(entry.repo)}
						<span class="shrink-0 text-foreground-muted">
							{pluralize(entry.commits, "commit", "commits")}
						</span>
					</span>
					{#if entry.recent.length > 0}
						<ul class="flex min-w-0 flex-col gap-2xs">
							{#each entry.recent as commit (commit.sha)}
								<li class="flex min-w-0">
									<Button
										href={resolve(
											`${repoPath(entry.repo)}/commit/${commit.sha}` as "/"
										)}
										variant="ghost"
										class="-mx-xs flex min-h-0 max-w-[calc(100%+2*var(--spacing-xs))] min-w-0 justify-start gap-xs px-xs py-2xs text-foreground-default"
									>
										<GitCommit
											class="size-3.5 shrink-0 text-foreground-muted"
											aria-hidden="true"
										/>
										<span dir="auto" class="min-w-0 truncate"
											>{commit.subject}</span
										>
										<span class="shrink-0 font-mono text-foreground-muted"
											>{commit.sha.slice(0, 4)}<span class="max-sm:hidden"
												>{commit.sha.slice(4, 8)}</span
											></span
										>
									</Button>
								</li>
							{/each}
						</ul>
					{/if}
				</div>
			{/each}
			{#if current.commitRepos.length < current.commitRepoCount}
				<p class="typography-paragraph-small text-foreground-subtle">
					Showing {formatCount(current.commitRepos.length)} of {pluralize(
						current.commitRepoCount,
						"repository",
						"repositories"
					)}.
				</p>
			{/if}
		</div>
	{/snippet}

	{@const sections = (
		[
			{
				key: "repos",
				icon: BookPlus,
				label: pluralize(current.repos.length, "new repository", "new repositories"),
				body: reposBody
			},
			{
				key: "pulls",
				icon: GitPullRequest,
				label: inRepos(
					pluralize(current.pulls.length, "pull request", "pull requests"),
					pullGroups.length
				),
				body: pullsBody
			},
			{
				key: "issues",
				icon: CircleDot,
				label: inRepos(
					pluralize(current.issues.length, "issue", "issues"),
					issueGroups.length
				),
				body: issuesBody
			},
			{
				key: "commits",
				icon: GitCommit,
				label:
					current.commitRepoCount > 0
						? inRepos(
								pluralize(current.commits, "commit", "commits"),
								current.commitRepoCount
							)
						: pluralize(current.commits, "commit", "commits"),
				body: commitsBody
			}
		] satisfies Section[]
	)
		.filter((section) =>
			section.key === "commits" ? current.commits > 0 : current[section.key].length > 0
		)
		.toSorted((a, b) => order.indexOf(a.key) - order.indexOf(b.key))}

	{#if sections.length > 0}
		<ol class="flex flex-col gap-sm">
			{#each sections as section, index (section.key)}
				{@const SectionIcon = section.icon}
				{@const sectionOpen = Boolean(expanded[section.key])}
				<li
					id={`${id}-${section.key}-section`}
					class="relative grid scroll-mt-sm scroll-mb-[calc(var(--spacing-md)+1px+var(--spacing-sm))] grid-cols-[--spacing(7)_minmax(0,1fr)] gap-x-sm"
				>
					{#if index < sections.length - 1}
						<span
							aria-hidden="true"
							class="absolute top-7 -bottom-sm left-3.5 w-px -translate-x-1/2 bg-border-default"
						></span>
					{/if}
					<button
						type="button"
						class="group/section col-span-2 grid cursor-pointer grid-cols-subgrid items-center text-left"
						aria-expanded={sectionOpen}
						aria-controls={`${id}-${section.key}`}
						onclick={() => {
							const opening = !sectionOpen;
							expanded[section.key] = opening;
							if (opening) void reveal(() => sectionOf(section.key));
						}}
					>
						<span
							class="relative flex size-7 items-center justify-center rounded-full border border-border-default bg-background-default transition-[background-color,border-color] duration-150 group-hover/section:border-border-strong group-hover/section:bg-background-subtle"
						>
							<SectionIcon class="size-3.5" aria-hidden="true" />
						</span>
						<span class="flex min-w-0 items-center justify-between gap-sm">
							<span
								class="truncate font-medium transition-[color] duration-150 group-hover/section:text-foreground-default {sectionOpen
									? 'text-foreground-default'
									: 'text-foreground-muted'}">{section.label}</span
							>
							<ChevronRight
								class="size-4 shrink-0 text-foreground-subtle transition-[rotate,color] duration-200 ease-out-strong group-hover/section:text-foreground-default motion-reduce:transition-[color] {sectionOpen
									? 'rotate-90'
									: ''}"
								aria-hidden="true"
							/>
						</span>
					</button>
					<div
						id={`${id}-${section.key}`}
						inert={!sectionOpen}
						class="col-start-2 grid transition-[grid-template-rows] duration-200 ease-out-strong motion-reduce:transition-opacity {sectionOpen
							? 'grid-rows-[1fr]'
							: 'grid-rows-[0fr] motion-reduce:opacity-0'}"
					>
						<div class="-mx-xs min-h-0 overflow-hidden px-xs">
							<div
								class={[
									"flex min-w-0 flex-col pt-sm",
									index < sections.length - 1 ? "pb-md" : "pb-2xs"
								]}
							>
								{@render section.body()}
							</div>
						</div>
					</div>
				</li>
			{/each}
		</ol>
	{:else}
		<EmptyState size="inline" message="No activity this month." />
	{/if}
{/snippet}

{#if sheet}
	<Modal
		drawer
		bind:open={
			() => open,
			(value) => {
				if (!value) onclose();
			}
		}
		title={month ? formatMonth(month.monthsAgo, { month: "long" }) : undefined}
	>
		{#if month}
			<div
				{id}
				bind:this={region}
				role="region"
				aria-label={`Activity in ${formatMonth(month.monthsAgo, { month: "long", year: "numeric" })}`}
				class="typography-paragraph-regular text-foreground-default"
			>
				{@render details(month)}
			</div>
		{/if}
	</Modal>
{:else}
	<div
		{id}
		bind:this={region}
		role="region"
		aria-label={month
			? `Activity in ${formatMonth(month.monthsAgo, { month: "long", year: "numeric" })}`
			: undefined}
		inert={!open}
		class="grid scroll-my-sm transition-[grid-template-rows] duration-250 ease-out-strong motion-reduce:transition-opacity {open
			? 'grid-rows-[1fr]'
			: 'grid-rows-[0fr] motion-reduce:opacity-0'}"
	>
		<div class="min-h-0 overflow-hidden">
			{#if month}
				<div
					{@attach slideIn(month.monthsAgo)}
					class="flex flex-col gap-sm rounded-b-md border border-t-0 border-border-default bg-background-subtle px-sm py-md typography-paragraph-regular text-foreground-default"
				>
					<h3 class="typography-heading-4">
						{formatMonth(month.monthsAgo, { month: "long" })}
					</h3>
					{@render details(month)}
				</div>
			{/if}
		</div>
	</div>
{/if}
