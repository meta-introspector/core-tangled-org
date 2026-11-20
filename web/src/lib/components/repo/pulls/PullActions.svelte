<script module lang="ts">
	export type MergeStyle = "rebase" | "merge" | "manual";

	const MERGE_STYLES: { style: MergeStyle; label: string }[] = [
		{ style: "rebase", label: "Rebase & merge" },
		{ style: "merge", label: "Merge" },
		{ style: "manual", label: "Manually mark as merged" }
	];
</script>

<script lang="ts">
	import Trash2 from "$icon/trash-2";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Button, { type ButtonVariants } from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import { mobile } from "#lib/mobile.svelte.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import SplitButton from "#lib/components/ui/SplitButton.svelte";
	import type { DropdownProps } from "#lib/components/ui/Dropdown.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import type { MirrorWait } from "#lib/components/repo/pulls/mirrorBehind.ts";
	import type { TicketState } from "#lib/api/records.ts";

	interface Props {
		pullState: TicketState;
		canChangeState?: boolean;
		/** covers the manual merge too, which is a state change the repo side owns */
		canMerge?: boolean;
		/** the merge check found conflicts, so the git-side merges cannot run */
		conflicted?: boolean;
		/** the mirror doesn't have the pull's head yet, so the git-side merges cannot run */
		waitingForMirror?: MirrorWait;
		/** the viewer may push to the source repo and the branch is still there */
		canDeleteBranch?: boolean;
		branch?: string;
		onChangeState?: (state: TicketState) => void;
		onMerge?: (style: MergeStyle) => void;
		onDeleteBranch?: () => void;
		loading?: boolean;
		error?: string;
		menuSide?: DropdownProps["side"];
		notices?: boolean;
		size?: ButtonVariants["size"];
	}

	let {
		pullState,
		canChangeState = false,
		canMerge = false,
		conflicted = false,
		waitingForMirror,
		canDeleteBranch = false,
		branch = "",
		onChangeState,
		onMerge,
		onDeleteBranch,
		loading = false,
		error,
		menuSide = "top",
		notices = true,
		size
	}: Props = $props();

	let deleteConfirmOpen = $state(false);
	let closeConfirmOpen = $state(false);

	const requestClose = () => {
		if (mobile.current) closeConfirmOpen = true;
		else onChangeState?.("closed");
	};

	const confirmClose = () => {
		closeConfirmOpen = false;
		onChangeState?.("closed");
	};

	const blockedReason = $derived(
		conflicted
			? "Conflicts with the target branch. Rebase and resubmit the pull request to merge."
			: waitingForMirror
				? "Available once this pull is prepared."
				: undefined
	);

	const options = $derived(
		MERGE_STYLES.map((option) => {
			const blocked = option.style !== "manual" && !!blockedReason;
			return {
				icon: GitMerge,
				label: option.label,
				description: blocked ? blockedReason : undefined,
				disabled: blocked,
				onclick: () => onMerge?.(option.style)
			};
		})
	);
</script>

<div class="flex gap-xs">
	{#if pullState === "open"}
		{#if canChangeState}
			<Button icon={GitPullRequestClosed} {size} disabled={loading} onclick={requestClose}
				>Close</Button
			>
		{/if}
		{#if canMerge}
			<SplitButton
				class="flex-1"
				variant="primary"
				side={menuSide}
				menuClass="w-80"
				{size}
				{options}
				{loading}
			/>
		{/if}
	{:else}
		{#if pullState === "closed" && canChangeState}
			<Button
				class="flex-1"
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
				class="flex-1"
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
