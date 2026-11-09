<script lang="ts">
	import SquareChartGantt from "$icon/square-chart-gantt";
	import CircleDot from "$icon/circle-dot";
	import FileDiff from "$icon/file-diff";
	import Layers from "$icon/layers";
	import GitPullRequest from "$icon/git-pull-request";
	import Layers2 from "$icon/layers-2";
	import MessagesSquare from "$icon/messages-square";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { sampleCommits } from "#lib/components/repo/pulls/PullCompose.samples.ts";
	import {
		sampleMarkup,
		samplePull as pull,
		sampleVersions
	} from "#routes/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]/PullViewSkeleton.samples.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import Tabs, { type TabDef } from "#lib/components/ui/Tabs.svelte";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import Ticket from "#lib/components/repo/tickets/Ticket.svelte";
	import PullCommitList from "#lib/components/repo/pulls/PullCommitList.svelte";
	import PullCommitListHeader from "#lib/components/repo/pulls/PullCommitListHeader.svelte";
	import PullDiscussion from "#lib/components/repo/pulls/PullDiscussion.svelte";
	import DiffView from "#lib/components/repo/DiffView.svelte";
	import { deps as sampleDeps, skeletonDiff } from "#lib/components/repo/DiffView.samples.ts";

	const tabs: TabDef[] = [
		{ id: "overview", label: "Overview", icon: SquareChartGantt, href: "" },
		{ id: "issues", label: "Issues", icon: CircleDot, count: 12, href: "" },
		{ id: "pulls", label: "Pulls", icon: GitPullRequest, count: 7, href: "" },
		{ id: "pipelines", label: "Pipelines", icon: Layers2, href: "" }
	];
	const sections = [
		{ id: "comments", label: "Comments", icon: MessagesSquare },
		{ id: "commits", label: "Commits", icon: Layers },
		{ id: "files", label: "Files", icon: FileDiff }
	];
	const lastVersion = sampleVersions.length - 1;
	const noop = async () => {};
</script>

<Skeleton loading>
	<div class="flex items-stretch gap-none max-sm:flex-col max-sm:px-2xs">
		<div class="min-w-0 flex-1 space-y-xs pt-md max-sm:pb-xs">
			<div>
				<Tabs {tabs} active="pulls" label="repository sections" />
				<Card class="space-y-lg">
					<Ticket
						ticket={pull}
						markup={sampleMarkup}
						reactionsAlwaysShow
						reactionsSummary="always"
					/>
				</Card>
			</div>
			<SegmentedControl value="comments" label="Section" class="flex w-full sm:hidden">
				{#each sections as { id, label, icon } (id)}
					<Segment value={id} {icon} class="flex-1">
						{label}
					</Segment>
				{/each}
			</SegmentedControl>
			<Card padding="small" class="space-y-xs max-sm:hidden">
				<PullCommitListHeader versions={sampleVersions} commits={sampleCommits} />
				<PullCommitList
					ownerHandle=""
					repoName=""
					commits={sampleCommits}
					selection={{
						mode: "range",
						range: { start: 0, end: sampleCommits.length - 1 },
						oncommit: () => {}
					}}
				/>
			</Card>
			<div class="max-sm:hidden">
				<DiffView deps={sampleDeps} diff={skeletonDiff} treeCollapsed />
			</div>
		</div>
		<div class="flex shrink-0 pl-xs max-sm:pl-0">
			<div class="relative w-84 shrink-0 pt-11.25 max-sm:w-full max-sm:pt-0">
				<aside
					class="flex h-full min-h-screen flex-col rounded-l-md border-y border-l border-border-default bg-background-default max-sm:min-h-0 max-sm:rounded-md max-sm:border"
				>
					<header class="h-11 border-b border-border-default max-sm:hidden">
						<div class="flex h-full items-center px-xs">
							<h2 class="flex items-center gap-xs px-sm typography-paragraph-regular">
								<MessagesSquare class="size-3.5 shrink-0" aria-hidden="true" />
								Comments
							</h2>
						</div>
					</header>
					<PullDiscussion
						ownerHandle=""
						repoName=""
						markup={sampleMarkup}
						currentVersion={lastVersion}
						versions={sampleVersions}
						comments={[]}
						commits={sampleCommits}
						onUpdateComment={noop}
						onDeleteComment={noop}
					/>
				</aside>
			</div>
		</div>
	</div>
</Skeleton>
