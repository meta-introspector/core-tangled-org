<script lang="ts">
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import Ban from "$icon/ban";
	import BookPlus from "$icon/book-plus";
	import CircleDot from "$icon/circle-dot";
	import GitCommit from "$icon/git-commit";
	import GitFork from "$icon/git-fork";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Card from "$lib/components/ui/Card.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import { formatCount } from "$lib/format";
	import type {
		ActivityIssue,
		ActivityPull,
		ActivityRepoRef,
		ProfileActivityData
	} from "$lib/components/profile/types";

	let { activity }: { activity: ProfileActivityData } = $props();

	const monthLabel = (monthsAgo: number): string =>
		monthsAgo === 0 ? "This month" : `${monthsAgo} month${monthsAgo === 1 ? "" : "s"} ago`;
	const countLabel = (count: number, singular: string, plural = `${singular}s`): string =>
		`${formatCount(count)} ${count === 1 ? singular : plural}`;
	const repoHref = (repo: ActivityRepoRef): string => `/${repo.ownerHandle}/${repo.name}`;
	const issueHref = (issue: ActivityIssue): ResolvedPathname =>
		`${resolve(`${repoHref(issue.repo)}/issues` as "/")}/${issue.uri}` as ResolvedPathname;
	const pullHref = (pull: ActivityPull): ResolvedPathname =>
		`${resolve(`${repoHref(pull.repo)}/pulls` as "/")}/${pull.uri}/latest` as ResolvedPathname;
	const stateCount = <T extends { state: string }>(items: T[], state: string): number =>
		items.filter((item) => item.state === state).length;
	const pullStateClass = (state: string): string => {
		if (state === "open") return "bg-background-success-emphasis";
		if (state === "merged") return "bg-background-info-emphasis";
		return "bg-background-emphasis dark:bg-background-subtle";
	};
</script>

{#if activity.months.length === 0}
	<EmptyState message="This user does not have any activity yet." />
{:else}
	<div class="flex flex-col gap-4">
		{#each activity.months as month (month.monthsAgo)}
			<Card padding="regular">
				<p class="mb-2 typography-monospace-small font-mono text-foreground-subtle">
					{monthLabel(month.monthsAgo)}
				</p>
				<div class="flex flex-col gap-1">
					{#if month.commits > 0}
						<div class="flex items-center gap-2">
							<GitCommit class="size-4 shrink-0" aria-hidden="true" />
							<span>Committed {countLabel(month.commits, "commit")}</span>
						</div>
					{/if}

					{#if month.repos.length > 0}
						<details>
							<summary
								class="flex cursor-pointer list-none items-center gap-2 hover:text-foreground-muted"
							>
								<BookPlus class="size-4 shrink-0" aria-hidden="true" />
								<span
									>Created {countLabel(
										month.repos.length,
										"repository",
										"repositories"
									)}</span
								>
							</summary>
							<div class="mb-2 flex flex-col gap-3 py-2 typography-paragraph-small">
								{#each month.repos as repo (repo.repoDid || `${repo.ownerHandle}/${repo.name}`)}
									<div
										class="flex min-w-0 items-center gap-2 text-foreground-muted"
									>
										{#if repo.forked}
											<GitFork
												class="size-4 shrink-0 text-foreground-subtle"
												aria-hidden="true"
											/>
										{:else}
											<BookPlus
												class="size-4 shrink-0 text-foreground-subtle"
												aria-hidden="true"
											/>
										{/if}
										<a
											href={resolve(repoHref(repo) as "/")}
											class="truncate text-foreground-default hover:underline"
										>
											{repo.ownerHandle}/{repo.name}
										</a>
									</div>
								{/each}
							</div>
						</details>
					{/if}

					{#if month.issues.length > 0}
						<details>
							<summary
								class="flex cursor-pointer list-none flex-wrap items-center gap-2 hover:text-foreground-muted"
							>
								<CircleDot class="size-4 shrink-0" aria-hidden="true" />
								<span>Created {countLabel(month.issues.length, "issue")}</span>
								{#if stateCount(month.issues, "open") > 0}
									<span
										class="rounded-sm bg-background-success-emphasis px-2 text-foreground-on-emphasis"
									>
										{formatCount(stateCount(month.issues, "open"))} open
									</span>
								{/if}
								{#if stateCount(month.issues, "closed") > 0}
									<span
										class="rounded-sm bg-background-emphasis px-2 text-foreground-on-emphasis dark:bg-background-subtle"
									>
										{formatCount(stateCount(month.issues, "closed"))} closed
									</span>
								{/if}
							</summary>
							<div class="mb-2 flex flex-col gap-3 py-2 typography-paragraph-small">
								{#each month.issues as issue (issue.uri)}
									<div
										class="flex min-w-0 items-center gap-2 text-foreground-muted"
									>
										{#if issue.state === "open"}
											<CircleDot
												class="size-4 shrink-0 text-foreground-success"
												aria-hidden="true"
											/>
										{:else}
											<Ban
												class="size-4 shrink-0 text-foreground-subtle"
												aria-hidden="true"
											/>
										{/if}
										<span class="shrink-0 text-foreground-subtle"
											>#{issue.rkey}</span
										>
										<span class="min-w-0 truncate">
											<a
												href={issueHref(issue)}
												class="text-foreground-default hover:underline"
											>
												{issue.title}
											</a>
											<span class="text-foreground-subtle"> on </span>
											<a
												href={resolve(repoHref(issue.repo) as "/")}
												class="text-foreground-default hover:underline"
											>
												{issue.repo.ownerHandle}/{issue.repo.name}
											</a>
										</span>
									</div>
								{/each}
							</div>
						</details>
					{/if}

					{#if month.pulls.length > 0}
						<details>
							<summary
								class="flex cursor-pointer list-none flex-wrap items-center gap-2 hover:text-foreground-muted"
							>
								<GitPullRequest class="size-4 shrink-0" aria-hidden="true" />
								<span>Created {countLabel(month.pulls.length, "pull request")}</span
								>
								{#each ["open", "merged", "closed"] as state (state)}
									{#if stateCount(month.pulls, state) > 0}
										<span
											class="rounded-sm px-2 text-foreground-on-emphasis {pullStateClass(
												state
											)}"
										>
											{formatCount(stateCount(month.pulls, state))}
											{state}
										</span>
									{/if}
								{/each}
							</summary>
							<div class="mb-2 flex flex-col gap-3 py-2 typography-paragraph-small">
								{#each month.pulls as pull (pull.uri)}
									<div
										class="flex min-w-0 items-center gap-2 text-foreground-muted"
									>
										{#if pull.state === "open"}
											<GitPullRequest
												class="size-4 shrink-0 text-foreground-success"
												aria-hidden="true"
											/>
										{:else if pull.state === "merged"}
											<GitMerge
												class="size-4 shrink-0 text-foreground-info"
												aria-hidden="true"
											/>
										{:else}
											<GitPullRequestClosed
												class="size-4 shrink-0 text-foreground-subtle"
												aria-hidden="true"
											/>
										{/if}
										<span class="shrink-0 text-foreground-subtle"
											>#{pull.rkey}</span
										>
										<span class="min-w-0 truncate">
											<a
												href={pullHref(pull)}
												class="text-foreground-default hover:underline"
											>
												{pull.title}
											</a>
											<span class="text-foreground-subtle"> on </span>
											<a
												href={resolve(repoHref(pull.repo) as "/")}
												class="text-foreground-default hover:underline"
											>
												{pull.repo.ownerHandle}/{pull.repo.name}
											</a>
										</span>
									</div>
								{/each}
							</div>
						</details>
					{/if}
				</div>
			</Card>
		{/each}
		{#if activity.truncated}
			<p class="px-2 typography-paragraph-small text-foreground-subtle">
				Some older activity is not shown.
			</p>
		{/if}
	</div>
{/if}
