<script lang="ts">
	import { tick, type Component, type Snippet } from "svelte";
	import type { Attachment } from "svelte/attachments";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { SvelteDate } from "svelte/reactivity";
	import { resolve } from "$app/paths";
	import BookPlus from "$icon/book-plus";
	import ChevronRight from "$icon/chevron-right";
	import CircleDot from "$icon/circle-dot";
	import GitCommit from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ActivityTicket from "#lib/components/profile/ActivityTicket.svelte";
	import { pluralize } from "#lib/format.ts";
	import {
		groupByRepo,
		repoPath,
		type ActivityMetric
	} from "#lib/components/profile/profileActivityChart.ts";
	import type { ActivityRepoRef, ProfileActivityMonth } from "#lib/components/profile/types.ts";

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

	let expanded = $state<Partial<Record<ActivityMetric, boolean>>>({});
	let region = $state<HTMLElement>();
	let previous: number | null = null;

	const reduceMotion = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

	$effect(() => {
		if (!focus) return;
		const { metric } = focus;
		expanded = { [metric]: true };
		tick().then(async () => {
			const section = document.getElementById(`${id}-${metric}-section`);
			if (!region || !section) return;
			await Promise.allSettled(
				region.getAnimations({ subtree: true }).map((animation) => animation.finished)
			);
			section.scrollIntoView({
				block: "nearest",
				behavior: reduceMotion() ? "auto" : "smooth"
			});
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
	<a
		href={repoHref(repo)}
		class="flex w-fit min-w-0 items-center gap-2xs text-foreground-default hover:underline"
	>
		<Avatar did={repo.ownerDid} handle={repo.ownerHandle} size="mini" />
		<span class="truncate">{repo.ownerHandle}/{repo.name}</span>
	</a>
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
			{@const issueGroups = groupByRepo(current.issues)}
			{@const pullGroups = groupByRepo(current.pulls)}

			{#snippet reposBody()}
				<ul class="flex min-w-0 flex-col gap-xs">
					{#each current.repos as repo (repoPath(repo))}
						<li class="flex min-w-0 flex-col gap-3xs">
							<span class="flex min-w-0 items-center justify-between gap-sm">
								{@render repoName(repo)}
								<span class="shrink-0">{repo.forked ? "Forked" : "Created"}</span>
							</span>
							{#if repo.description}
								<p>{repo.description}</p>
							{/if}
						</li>
					{/each}
				</ul>
			{/snippet}

			{#snippet ticketsBody(
				kind: "issues" | "pulls",
				groups: typeof issueGroups | typeof pullGroups
			)}
				{#each groups as group (repoPath(group.repo))}
					<div class="flex min-w-0 flex-col gap-3xs">
						{@render repoName(group.repo)}
						<ul class="flex min-w-0 flex-col">
							{#each group.items as ticket (ticket.uri)}
								<li class="flex min-w-0"><ActivityTicket {ticket} {kind} /></li>
							{/each}
						</ul>
					</div>
				{/each}
			{/snippet}

			{#snippet pullsBody()}
				{@render ticketsBody("pulls", pullGroups)}
			{/snippet}

			{#snippet issuesBody()}
				{@render ticketsBody("issues", issueGroups)}
			{/snippet}

			{#snippet commitsBody()}
				<ul class="flex min-w-0 flex-col gap-xs">
					{#each current.commitRepos as entry (repoPath(entry.repo))}
						<li class="flex min-w-0 items-center justify-between gap-sm">
							{@render repoName(entry.repo)}
							<a
								href={resolve(`${repoPath(entry.repo)}/commits/HEAD` as "/")}
								class="shrink-0 text-foreground-default hover:underline"
							>
								{pluralize(entry.commits, "commit", "commits")}
							</a>
						</li>
					{/each}
				</ul>
			{/snippet}

			{@const sections = (
				[
					{
						key: "repos",
						icon: BookPlus,
						label: pluralize(
							current.repos.length,
							"new repository",
							"new repositories"
						),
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
						label: inRepos(
							pluralize(current.commits, "commit", "commits"),
							current.commitRepos.length
						),
						body: commitsBody
					}
				] satisfies Section[]
			).filter((section) =>
				section.key === "commits"
					? current.commitRepos.length > 0
					: current[section.key].length > 0
			)}

			<div
				{@attach slideIn(current.monthsAgo)}
				class="rounded-b-md border border-t-0 border-border-default bg-background-subtle px-sm py-md typography-paragraph-regular text-foreground-default"
			>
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
									class="col-span-2 grid cursor-pointer grid-cols-subgrid items-center text-left"
									aria-expanded={sectionOpen}
									aria-controls={`${id}-${section.key}`}
									onclick={() => (expanded[section.key] = !sectionOpen)}
								>
									<span
										class="relative flex size-7 items-center justify-center rounded-full border border-border-default bg-background-default"
									>
										<SectionIcon class="size-3.5" aria-hidden="true" />
									</span>
									<span class="flex min-w-0 items-center justify-between gap-sm">
										<span class="truncate font-medium">{section.label}</span>
										<ChevronRight
											class="size-4 shrink-0 transition-transform duration-200 ease-out-strong {sectionOpen
												? 'rotate-90'
												: ''}"
											aria-hidden="true"
										/>
									</span>
								</button>
								<div
									id={`${id}-${section.key}`}
									inert={!sectionOpen}
									class="col-start-2 grid transition-[grid-template-rows,opacity] duration-200 ease-out-strong motion-reduce:transition-opacity {sectionOpen
										? 'grid-rows-[1fr] opacity-100'
										: 'grid-rows-[0fr] opacity-0'}"
								>
									<div class="min-h-0 overflow-hidden">
										<div class="flex min-w-0 flex-col gap-sm pt-xs pb-2xs">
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
			</div>
		{/if}
	</div>
</div>
