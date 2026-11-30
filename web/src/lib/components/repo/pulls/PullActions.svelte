<script lang="ts">
	import Trash2 from "$icon/trash-2";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Button, { type ButtonVariants } from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import { mobile } from "#lib/mobile.svelte.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import Kbd from "#lib/components/ui/Kbd.svelte";
	import type { MirrorWait } from "#lib/components/repo/pulls/mirrorBehind.ts";
	import type { TicketState } from "#lib/api/records.ts";
	import type { $input as MergeCommitInput } from "#lib/api/lexicons/types/org/tangled/temp/git/mergeCommit.ts";
	import { mergeAction } from "#lib/components/repo/pulls/MergeCompose.svelte";
	import type { MergeDraft } from "#lib/components/repo/pulls/mergeDraft.svelte.ts";

	interface Props {
		pullState: TicketState;
		canChangeState?: boolean;
		/** covers the manual merge too, which is a state change the repo side owns */
		canMerge?: boolean;
		/** the mirror doesn't have the pull's head yet, so the git-side merges cannot run */
		waitingForMirror?: MirrorWait;
		/** the viewer may push to the source repo and the branch is still there */
		canDeleteBranch?: boolean;
		branch?: string;
		draft: MergeDraft;
		onStartMerge?: () => void;
		onMerge?: (style: MergeCommitInput["style"]) => void;
		onMarkMerged?: () => void;
		onChangeState?: (state: TicketState) => void;
		onDeleteBranch?: () => void;
		loading?: boolean;
		error?: string;
		notices?: boolean;
		size?: ButtonVariants["size"];
	}

	let {
		pullState,
		canChangeState = false,
		canMerge = false,
		waitingForMirror,
		canDeleteBranch = false,
		branch = "",
		draft,
		onStartMerge,
		onMerge,
		onMarkMerged,
		onChangeState,
		onDeleteBranch,
		loading = false,
		error,
		notices = true,
		size
	}: Props = $props();

	let deleteConfirmOpen = $state(false);
	let closeConfirmOpen = $state(false);
	let mergeHovered = $state(false);
	let shiftHeld = $state(false);
	const trackShift = (event: KeyboardEvent | PointerEvent) => (shiftHeld = event.shiftKey);

	const startMerge = (event: MouseEvent) => {
		if (!event.shiftKey) return onStartMerge?.();
		const style = draft.confirm();
		if (style === "manual") onMarkMerged?.();
		else onMerge?.(style);
	};

	const requestClose = () => {
		if (mobile.current) closeConfirmOpen = true;
		else onChangeState?.("closed");
	};

	const confirmClose = () => {
		closeConfirmOpen = false;
		onChangeState?.("closed");
	};
</script>

<div class="flex gap-xs">
	{#if pullState === "open"}
		{#if canChangeState}
			<Button icon={GitPullRequestClosed} {size} disabled={loading} onclick={requestClose}
				>Close</Button
			>
		{/if}
		{#if canMerge}
			<Tooltip class="flex-1">
				{#snippet content()}
					<Kbd inverted>Shift</Kbd>+click to merge without the form
				{/snippet}
				<Button
					class="w-full"
					variant="primary"
					icon={GitMerge}
					{size}
					disabled={loading}
					onpointerenter={(event) => {
						mergeHovered = true;
						trackShift(event);
					}}
					onpointerleave={() => (mergeHovered = false)}
					onclick={startMerge}
					data-testid="merge"
				>
					{(mergeHovered && shiftHeld && mergeAction(draft.style)) || "Merge"}
				</Button>
			</Tooltip>
		{/if}
	{:else}
		{#if pullState === "closed" && canChangeState}
			<Button
				class="grow"
				icon={GitPullRequest}
				{size}
				disabled={loading}
				onclick={() => onChangeState?.("open")}
			>
				Reopen
			</Button>
		{/if}
		{#if canDeleteBranch}
			<Button
				variant="destructive"
				class="grow"
				icon={Trash2}
				{size}
				{loading}
				onclick={() => (deleteConfirmOpen = true)}
			>
				Delete branch
			</Button>
		{/if}
	{/if}
</div>
{#if notices && pullState === "open" && canMerge && waitingForMirror}
	<div
		data-testid="mirrorWait"
		data-state={waitingForMirror}
		class="flex items-center gap-xs typography-paragraph-small text-foreground-muted"
	>
		{#if waitingForMirror === "waiting"}
			<Spinner class="size-3.5 shrink-0" />
			<span>Still preparing this pull, merging will be available in a moment.</span>
		{:else}
			<span
				>Still preparing this pull, it's taking longer than usual. Refresh the page to check
				again.</span
			>
		{/if}
	</div>
{/if}
{#if notices}
	<ErrorAlert label={error} />
{/if}
<svelte:window onkeydown={trackShift} onkeyup={trackShift} />
<ConfirmModal
	bind:open={deleteConfirmOpen}
	title="Delete branch {branch}?"
	confirmLabel="Delete branch"
	{loading}
	onconfirm={() => {
		deleteConfirmOpen = false;
		onDeleteBranch?.();
	}}
/>
<ConfirmModal
	bind:open={closeConfirmOpen}
	title="Close this pull request?"
	description="You can reopen it at any time."
	confirmLabel="Close pull request"
	onconfirm={confirmClose}
/>
