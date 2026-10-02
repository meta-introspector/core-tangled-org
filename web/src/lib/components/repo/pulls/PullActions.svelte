<script module lang="ts">
	export type MergeStyle = "rebase" | "manual";

	const MERGE_STYLES: {
		style: MergeStyle;
		label: string;
		buttonLabel: string;
	}[] = [
		{ style: "rebase", label: "Rebase", buttonLabel: "Merge (rebase)" },
		{ style: "manual", label: "Manually mark as merged", buttonLabel: "Merge (manual)" }
	];
</script>

<script lang="ts">
	import Circle from "$icon/circle";
	import Trash2 from "$icon/trash-2";
	import GitMerge from "$icon/git-merge";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import SplitButton from "$lib/components/ui/SplitButton.svelte";
	import type { TicketState } from "$lib/api/records";

	interface Props {
		pullState: TicketState;
		canChangeState?: boolean;
		/** covers the manual merge too, which is a state change the repo side owns */
		canMerge?: boolean;
		/** the merge check found conflicts, so the git-side merges cannot run */
		conflicted?: boolean;
		/** the viewer may push to the source repo and the branch is still there */
		canDeleteBranch?: boolean;
		onChangeState?: (state: TicketState) => void;
		onMerge?: (style: MergeStyle) => void;
		onDeleteBranch?: () => void;
		loading?: boolean;
		error?: string;
	}

	let {
		pullState,
		canChangeState = false,
		canMerge = false,
		conflicted = false,
		canDeleteBranch = false,
		onChangeState,
		onMerge,
		onDeleteBranch,
		loading = false,
		error
	}: Props = $props();

	let mergeChoice = $state(0);

	const options = $derived(
		MERGE_STYLES.map((option) => ({
			icon: GitMerge,
			label: option.label,
			buttonLabel: option.buttonLabel,
			onclick: () => onMerge?.(option.style)
		}))
	);
	const armed = $derived(MERGE_STYLES[Math.min(mergeChoice, MERGE_STYLES.length - 1)]);
</script>

<div class="flex gap-1.5">
	{#if pullState === "open"}
		{#if canChangeState}
			<Button
				icon={GitPullRequestClosed}
				disabled={loading}
				onclick={() => onChangeState?.("closed")}
			>
				Close
			</Button>
		{/if}
		{#if canMerge}
			<SplitButton
				class="flex-1"
				variant="primary"
				bind:selected={mergeChoice}
				{options}
				{loading}
				disabled={armed.style !== "manual" && conflicted}
			/>
		{/if}
	{:else}
		{#if pullState === "closed" && canChangeState}
			<Button icon={Circle} disabled={loading} onclick={() => onChangeState?.("open")}>
				Reopen
			</Button>
		{/if}
		{#if canDeleteBranch}
			<Button
				variant="destructive"
				class="flex-1"
				icon={Trash2}
				{loading}
				onclick={onDeleteBranch}
			>
				Delete Branch
			</Button>
		{/if}
	{/if}
</div>
<ErrorAlert label={error} />
