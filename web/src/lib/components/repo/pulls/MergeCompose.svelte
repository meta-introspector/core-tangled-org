<script module lang="ts">
	import { tv } from "tailwind-variants";
	import type { $input as MergeCommitInput } from "#lib/api/lexicons/types/org/tangled/temp/git/mergeCommit.ts";
	import type { MergeDraft, MergeStyle } from "#lib/components/repo/pulls/mergeDraft.svelte.ts";

	const MERGE_STYLES: {
		style: MergeStyle;
		heading: string;
		description: string;
		action: string;
	}[] = [
		{
			style: "merge",
			heading: "Merge commit",
			description: "Keep all commits and add a merge commit.",
			action: "Create a merge commit"
		},
		{
			style: "rebase",
			heading: "Rebase",
			description: "Apply each commit to the target branch.",
			action: "Rebase and merge"
		},
		{
			style: "squash",
			heading: "Squash",
			description: "Add all changes as a single commit.",
			action: "Squash and merge"
		},
		{
			style: "manual",
			heading: "Manual",
			description: "Update the pull request status only.",
			action: "Mark as merged"
		}
	];

	export const mergeAction = (style: MergeStyle) =>
		MERGE_STYLES.find((option) => option.style === style)?.action;

	type Commit = { col: number; branch?: number };
	const commits: Commit[] = [
		{ col: 0 },
		{ col: 1 },
		{ col: 2 },
		{ col: 2, branch: 1 },
		{ col: 3, branch: 1 },
		{ col: 3 },
		{ col: 4 }
	];
	const originalTarget = 2;
	const pullTip = 4;
	const targetByMethod: Record<MergeStyle, number> = {
		manual: originalTarget,
		squash: 5,
		rebase: 6,
		merge: 6
	};
	const edges: { from: number; to: number; methods?: MergeStyle[] }[] = [
		{ from: 0, to: 1 },
		{ from: 1, to: originalTarget },
		{ from: 1, to: 3 },
		{ from: 3, to: pullTip },
		{ from: originalTarget, to: 6, methods: ["merge"] },
		{ from: pullTip, to: 6, methods: ["merge"] },
		{ from: originalTarget, to: 5, methods: ["rebase", "squash"] },
		{ from: 5, to: 6, methods: ["rebase"] }
	];
	const history = [0, 1, originalTarget, 3, 5];

	const STEP = 26;
	const R = 5;
	const LANE = 6;
	const LANE_GAP = 28;
	const targetTipColor = "text-ansi-cyan";
	const pullTipColor = "text-ansi-magenta";

	const point = (commit: Commit) => ({
		x: LANE + (commit.branch ?? 0) * LANE_GAP,
		y: 12 + (4 - commit.col) * STEP
	});

	const styleTab = tv({
		base: "flex min-w-0 flex-col gap-1 rounded-md p-xs text-start wrap-anywhere focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-border-focus disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:bg-transparent @narrow:p-sm",
		variants: {
			active: {
				true: "cursor-default border border-border-default bg-background-default shadow-xs",
				false: "cursor-pointer border border-transparent hover:bg-background-default/60"
			}
		}
	});
</script>

<script lang="ts">
	import { prefersReducedMotion } from "svelte/motion";
	import GitMerge from "$icon/git-merge";
	import Button from "#lib/components/ui/Button.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import StepMarker from "#lib/components/ui/StepMarker.svelte";
	import Textarea from "#lib/components/ui/Textarea.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import StaleReload from "#lib/components/ui/StaleReload.svelte";
	import { StaleEditError } from "#lib/api/cob.ts";
	import { CROSSFADE_DURATION, CROSSFADE_EASING } from "#lib/motion/spring.ts";

	interface Props {
		draft: MergeDraft;
		targetBranch: string;
		pullId: string;
		onMerge?: (style: MergeCommitInput["style"]) => void;
		onMarkMerged?: () => void;
		oncancel?: () => void;
		loading?: boolean;
		error?: string;
		cause?: unknown;
	}

	let {
		draft,
		targetBranch,
		pullId,
		onMerge,
		onMarkMerged,
		oncancel,
		loading = false,
		error,
		cause
	}: Props = $props();

	const methodId = $props.id();
	const blockedReason = $derived(draft.blockedReason());
	const hasCommitMessage = $derived(draft.style === "merge" || draft.style === "squash");
	const stale = $derived(cause instanceof StaleEditError);

	const resizeDetails = (content: HTMLDivElement) => {
		const frame = content.parentElement;
		if (!frame) return;

		let previousHeight: number | undefined;
		let previousMethod: MergeStyle | undefined;
		let animation: Animation | undefined;

		const observer = new ResizeObserver(() => {
			const height = content.offsetHeight;
			const method = draft.style;
			const changed = method !== previousMethod;
			const animating =
				animation?.playState === "running" || animation?.playState === "paused";
			const from = animating ? frame.offsetHeight : previousHeight;
			if (height === previousHeight && !changed) return;

			previousHeight = height;
			previousMethod = method;
			if (from === undefined || (!changed && !animating)) return;
			animation?.cancel();
			if (height !== from && !prefersReducedMotion.current)
				animation = frame.animate(
					{ height: [`${from}px`, `${height}px`], overflowY: ["clip", "clip"] },
					{ duration: CROSSFADE_DURATION, easing: CROSSFADE_EASING }
				);
		});
		observer.observe(content);
		return () => {
			observer.disconnect();
			animation?.cancel();
		};
	};

	const submit = () => {
		const style = draft.confirm();
		if (style === "manual") onMarkMerged?.();
		else onMerge?.(style);
	};
</script>

{#snippet graph(caption: string, method: MergeStyle, animated = false)}
	{@const target = targetByMethod[method]}
	{@const original = point(commits[originalTarget])}
	{@const pull = point(commits[pullTip])}
	{@const targetOffset = `translateY(${point(commits[target]).y - original.y}px)`}
	<figure
		class="m-0 min-w-0 space-y-2xs md:@narrow:pb-lg"
		style:--graph-duration={animated ? `${CROSSFADE_DURATION}ms` : undefined}
		style:--graph-easing={animated ? CROSSFADE_EASING : undefined}
	>
		<figcaption class="typography-paragraph-small font-medium text-foreground-muted">
			{caption}
		</figcaption>
		<div class="grid grid-cols-[minmax(0,1fr)_2.5rem_minmax(0,1fr)] items-start gap-x-2xs">
			<span
				class={[
					"graph-tip text-end typography-monospace-small wrap-anywhere",
					targetTipColor
				]}
				style:margin-block-start="{original.y - 8}px"
				style:transform={targetOffset}>{targetBranch}</span
			>
			<svg width="40" height="124" viewBox="0 0 40 124" aria-hidden="true">
				{#each edges as { from, to, methods } (`${from}-${to}`)}
					{@const a = point(commits[from])}
					{@const b = point(commits[to])}
					{@const visible = !methods || methods.includes(method)}
					{@const mergeConnection = from === pullTip}
					<path
						d="M {a.x} {a.y} C {a.x} {b.y}, {b.x} {a.y}, {b.x} {b.y}"
						fill="none"
						class={[
							"graph-fade stroke-foreground-disabled",
							mergeConnection && "merge-connection"
						]}
						stroke-width="2"
						opacity={visible ? 1 : 0}
						pathLength={mergeConnection ? 1 : undefined}
						stroke-dasharray={mergeConnection ? 1 : undefined}
						stroke-dashoffset={mergeConnection ? (visible ? 0 : 1) : undefined}
					/>
				{/each}
				{#each history as i (i)}
					{@const { x, y } = point(commits[i])}
					<circle
						cx={x}
						cy={y}
						r={R - 1}
						class="graph-fade fill-background-default stroke-foreground-placeholder"
						stroke-width="2"
						opacity={i === target || (i === 5 && method !== "rebase") ? 0 : 1}
					/>
				{/each}
				<circle cx={pull.x} cy={pull.y} r={R} class={["fill-current", pullTipColor]} />
				<circle
					cx={original.x}
					cy={original.y}
					r={R}
					class={["graph-tip fill-current", targetTipColor]}
					style:transform={targetOffset}
				/>
			</svg>
			<span
				class={["typography-monospace-small wrap-anywhere", pullTipColor]}
				style:margin-block-start="{pull.y - 8}px">pr-{pullId}</span
			>
		</div>
	</figure>
{/snippet}

<div class="@container flex min-w-0 flex-col gap-md" aria-busy={loading}>
	<div class="ps-[calc(var(--spacing-xs)+1px)]">
		<div
			class={[
				"flex flex-col gap-md border-s border-border-default ps-xl",
				hasCommitMessage
					? "[border-image:linear-gradient(transparent_var(--spacing-sm),var(--color-border-default)_var(--spacing-sm))_1]"
					: "[border-image:linear-gradient(transparent_var(--spacing-sm),var(--color-border-default)_var(--spacing-sm),transparent)_1]"
			]}
		>
			<div class="flex flex-col gap-xs">
				<div class="-ms-9 flex items-baseline gap-sm">
					<StepMarker class="shrink-0">1</StepMarker>
					<h2 id={methodId} class="my-none typography-paragraph-large font-medium">
						Merge method
					</h2>
				</div>
				<div
					role="group"
					aria-labelledby={methodId}
					aria-describedby={blockedReason ? `${methodId}-reason` : undefined}
					class="grid grid-cols-2 gap-1 rounded-[calc(var(--radius-md)+var(--spacing)*1.5+1px)] border border-border-default bg-background-subtle p-1.5 @narrow:grid-cols-4"
				>
					{#each MERGE_STYLES as option (option.style)}
						<button
							type="button"
							disabled={loading || (option.style !== "manual" && !!blockedReason)}
							aria-pressed={draft.style === option.style}
							class={styleTab({ active: draft.style === option.style })}
							onclick={() => (draft.style = option.style)}
							data-testid="mergeStyle"
							data-style={option.style}
						>
							<span class="typography-paragraph-small font-medium"
								>{option.heading}</span
							>
							<span class="typography-paragraph-small text-foreground-muted"
								>{option.description}</span
							>
						</button>
					{/each}
				</div>
				{#if blockedReason}
					<p
						id="{methodId}-reason"
						class="typography-paragraph-small text-foreground-muted"
					>
						{blockedReason}
					</p>
				{/if}
			</div>
			<div
				class="grid w-full gap-md rounded-md border border-border-default px-sm pt-sm pb-2xl md:@narrow:grid-cols-[minmax(0,1fr)_1px_minmax(0,1fr)] md:@narrow:pb-sm"
			>
				{@render graph("Before", "manual")}
				<div
					aria-hidden="true"
					class="h-px self-stretch bg-border-default md:@narrow:h-auto"
				></div>
				{@render graph("After", draft.style, true)}
			</div>
		</div>
		<div>
			<div {@attach resizeDetails}>
				{#if hasCommitMessage}
					{@const messageKey = draft.style === "merge" ? "mergeMessage" : "squashMessage"}
					<div
						class="border-s border-border-default ps-xl pt-md [border-image:linear-gradient(var(--color-border-default),transparent)_1]"
					>
						<Field>
							{#snippet children({ id })}
								<div class="-ms-9 flex items-baseline gap-sm">
									<StepMarker class="shrink-0">2</StepMarker>
									<label for={id} class="typography-paragraph-large font-medium"
										>Commit message</label
									>
								</div>
								<Textarea
									{id}
									class="w-full font-mono"
									name="message"
									rows={4}
									disabled={loading}
									bind:value={draft[messageKey]}
								/>
							{/snippet}
						</Field>
					</div>
				{:else if draft.style === "manual"}
					<p
						class="border-s border-transparent ps-xl pt-md typography-paragraph-small text-foreground-muted"
					>
						Merge the changes locally and push to the target branch before marking this
						pull request as merged.
					</p>
				{/if}
			</div>
		</div>
	</div>

	<ErrorAlert label={error} class="wrap-anywhere" />
	<div class="flex items-center justify-end gap-xs">
		<Button disabled={loading} onclick={oncancel}>Cancel</Button>
		{#if stale}
			<StaleReload {cause} />
		{:else}
			<Button
				variant="primary"
				class="min-w-0 wrap-anywhere"
				icon={GitMerge}
				{loading}
				onclick={submit}
				data-testid="mergeSubmit">{mergeAction(draft.style)}</Button
			>
		{/if}
	</div>
</div>

<style>
	.graph-fade {
		transition: opacity var(--graph-duration, 0ms) var(--graph-easing, ease-out);
	}

	@media (prefers-reduced-motion: no-preference) {
		.graph-tip {
			transition: transform var(--graph-duration, 0ms) var(--graph-easing, ease-out);
		}

		.merge-connection {
			transition-property: opacity, stroke-dashoffset;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.merge-connection {
			stroke-dashoffset: 0;
		}
	}
</style>
