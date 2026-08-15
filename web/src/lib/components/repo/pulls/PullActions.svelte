<script module lang="ts">
	export interface PullActionsState {
		canPush?: boolean;
		isAuthor?: boolean;
		mergeCheck?: { error?: string; conflicts?: { filename?: string; reason?: string }[] };
		upToDate?: boolean;
		branchDelete?: { repo: string; branch: string };
		isForkBased?: boolean;
		hasPipeline?: boolean;
		spindle?: string;
		changedWorkflows?: string[];
		pullId?: string;
		targetBranch?: string;
	}
</script>

<script lang="ts">
	import Ban from "$icon/ban";
	import CirclePlay from "$icon/circle-play";
	import FileWarning from "$icon/file-warning";
	import GitBranch from "$icon/git-branch";
	import GitMerge from "$icon/git-merge";
	import MessageSquarePlus from "$icon/message-square-plus";
	import RefreshCcwDot from "$icon/refresh-ccw-dot";
	import Reply from "$icon/reply";
	import RotateCcw from "$icon/rotate-ccw";
	import ShieldCheck from "$icon/shield-check";
	import TriangleAlert from "$icon/triangle-alert";
	import X from "$icon/x";
	import { createAction } from "$lib/action.svelte";
	import { putPullStatus } from "$lib/api/pull";
	import { getAuth } from "$lib/auth.svelte";
	import CommentEditor from "$lib/components/comment/CommentEditor.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import type { PullState } from "$lib/api/records";
	import type { ThreadInput } from "$lib/components/comment/comments";
	import type { MarkupContext } from "$lib/markup";
	import type { PullStatePillVariants } from "./PullStatePill.svelte";

	interface Props {
		roundIdx: number;
		// merge, resubmit, close and reopen apply only to the newest version
		latest: boolean;
		state: PullStatePillVariants["state"];
		markup: MarkupContext;
		actions?: PullActionsState;
		// subjectUri and subjectCid identify the pull this comment attaches to. the
		// record needs the two values to make a strongRef.
		subjectUri: string;
		subjectCid?: string;
		onstatechange?: (state: PullState) => void;
		onsubmitted?: (round: number, submitted: ThreadInput) => void;
	}

	let {
		roundIdx,
		latest,
		state: pullState,
		markup,
		actions,
		subjectUri,
		subjectCid,
		onstatechange,
		onsubmitted
	}: Props = $props();

	const auth = getAuth();

	let composing = $state(false);

	// close and reopen add to one append-only status record. the caller shows the new
	// state before bobbin returns it, because bobbin does not send the write back immediately
	const transition = createAction(async (next: PullState) => {
		const agent = auth.agent;
		if (!agent) throw new Error("You must be signed in.");
		await putPullStatus(agent, subjectUri, next);
		onstatechange?.(next);
	});

	const busy = $derived(transition.loading);

	const isOpen = $derived(pullState === "open");
	const isClosed = $derived(pullState === "closed");
	const isConflicted = $derived(
		Boolean(actions?.mergeCheck?.error) || (actions?.mergeCheck?.conflicts?.length ?? 0) > 0
	);
	const canModify = $derived(actions?.isAuthor === true || actions?.canPush === true);
	const showRunCi = $derived(
		actions?.canPush === true &&
			isOpen &&
			latest &&
			actions?.isForkBased === true &&
			actions?.hasPipeline !== true &&
			(actions?.spindle ?? "") !== ""
	);
	const workflowsChanged = $derived((actions?.changedWorkflows?.length ?? 0) > 0);
</script>

{#if auth.currentUser}
	<div id="action-card-{roundIdx}" class="relative flex flex-col gap-2 p-2">
		{#if latest && actions?.upToDate === false}
			<div
				class="relative rounded-sm border border-border-default bg-background-warning-subtle px-6 py-2 shadow-xs"
			>
				<div class="flex items-center gap-2 text-foreground-warning">
					<TriangleAlert class="size-4" aria-hidden="true" />
					<span class="font-medium"
						>This branch has been updated, consider resubmitting</span
					>
				</div>
			</div>
		{/if}

		{#if composing}
			<CommentEditor
				{subjectUri}
				{subjectCid}
				pullRoundIdx={roundIdx}
				authorDid={auth.currentUser.did}
				authorHandle={auth.currentUser.handle}
				{markup}
				rows={8}
				placeholder="Add to the discussion..."
				submitLabel="Reply"
				submitIcon={Reply}
				autofocus
				onsubmitted={(submitted) => {
					composing = false;
					onsubmitted?.(roundIdx, submitted);
				}}
				oncancel={() => (composing = false)}
			/>
		{:else}
			<div id="actions-{roundIdx}" class="relative flex flex-wrap gap-2">
				<Button
					type="button"
					size="small"
					variant="ghost"
					icon={MessageSquarePlus}
					title="Toggle comment form"
					onclick={() => (composing = true)}
				>
					<span>Comment</span>
				</Button>

				{#if actions?.branchDelete}
					<Button
						type="button"
						size="small"
						variant="ghost"
						icon={GitBranch}
						class="text-foreground-danger hover:text-foreground-danger-strong"
						disabled
					>
						Delete branch
					</Button>
				{/if}

				{#if showRunCi}
					<Button
						type="button"
						size="small"
						variant="ghost"
						icon={CirclePlay}
						popovertarget="run-ci-{actions?.pullId ?? roundIdx}"
						popovertargetaction="toggle"
						class="shrink-0"
					>
						Run CI
					</Button>
				{/if}

				{#if actions?.canPush && isOpen && latest}
					<Button
						type="button"
						size="small"
						variant="ghost"
						icon={GitMerge}
						disabled={isConflicted}
						title="Merge pull request"
					>
						Merge
					</Button>
				{/if}

				{#if actions?.isAuthor && isOpen && latest}
					<Button
						type="button"
						size="small"
						variant="ghost"
						icon={RotateCcw}
						class="disabled:cursor-not-allowed disabled:opacity-50"
						disabled={actions?.upToDate !== false}
						title={actions?.upToDate !== false
							? "Update this branch to resubmit this pull request"
							: "Resubmit this pull request"}
					>
						Resubmit
					</Button>
				{/if}

				{#if canModify && isOpen && latest}
					<Button
						type="button"
						size="small"
						variant="ghost"
						icon={Ban}
						disabled={busy}
						onclick={() => !busy && transition.run("closed")}
					>
						{transition.args?.[0] === "closed" ? "Closing..." : "Close"}
					</Button>
				{/if}

				{#if canModify && isClosed && latest}
					<Button
						type="button"
						size="small"
						variant="ghost"
						icon={RefreshCcwDot}
						disabled={busy}
						onclick={() => !busy && transition.run("open")}
					>
						{transition.args?.[0] === "open" ? "Reopening..." : "Reopen"}
					</Button>
				{/if}
			</div>

			{#if transition.error}
				<div id="pull-action-error"><ErrorAlert label={transition.error} /></div>
			{/if}
		{/if}

		<!-- the merge check is in the round header's `#mergecheck-banner`,
		     the same place the appview swaps it into -->

		{#if showRunCi}
			<!-- the appview's runCiModal, a native popover -->
			<div
				id="run-ci-{actions?.pullId ?? roundIdx}"
				popover="auto"
				class="w-full overflow-visible rounded-sm border border-border-default bg-background-default p-4 text-foreground-default shadow-regular backdrop:bg-alpha-dark-50 md:w-96"
			>
				<form onsubmit={(e) => e.preventDefault()} class="flex flex-col gap-2">
					<span class="p-0 typography-paragraph-large font-medium">Run CI</span>

					<div class="flex items-center gap-2 text-foreground-warning">
						<TriangleAlert class="size-4" aria-hidden="true" />
						<span class="font-medium">
							{workflowsChanged
								? "Workflow files changed"
								: "Workflow needs approval"}
						</span>
					</div>

					{#if workflowsChanged}
						<ul class="space-y-1 overflow-x-auto pl-6">
							{#each actions?.changedWorkflows ?? [] as file (file)}
								<li class="flex items-center whitespace-nowrap">
									<FileWarning
										class="mr-1.5 size-4 shrink-0 text-foreground-warning"
										aria-hidden="true"
									/>
									<span class="typography-monospace-small">{file}</span>
								</li>
							{/each}
						</ul>
						<p class="typography-paragraph-small text-foreground-subtle">
							Workflow files changed in this round. Are you sure you want to run CI?
						</p>
					{:else}
						<p class="typography-paragraph-small text-foreground-subtle">
							This fork-based pull request needs approval to run CI. Are you sure?
						</p>
					{/if}

					<div class="flex gap-2 pt-2">
						<Button
							type="button"
							icon={X}
							class="w-1/2 text-foreground-danger hover:text-foreground-danger-strong"
							popovertarget="run-ci-{actions?.pullId ?? roundIdx}"
							popovertargetaction="hide"
						>
							Cancel
						</Button>
						<Button type="submit" icon={ShieldCheck} class="w-1/2">Approve</Button>
					</div>
				</form>
			</div>
		{/if}
	</div>
{/if}
