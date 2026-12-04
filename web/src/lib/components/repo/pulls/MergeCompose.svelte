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
			description: "Join both histories with a merge commit.",
			action: "Create a merge commit"
		},
		{
			style: "rebase",
			heading: "Rebase",
			description: "Replay the PR commits on the target branch.",
			action: "Rebase and merge"
		},
		{
			style: "squash",
			heading: "Squash",
			description: "Combine the PR commits into one new commit.",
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
	type CommitKind = "existing" | "pull" | "created";
	type CommitShape = "circle" | "square";
	const commitMarks: {
		index: number;
		kind: CommitKind;
		shape: CommitShape;
		methods?: MergeStyle[];
	}[] = [
		{ index: 0, kind: "existing", shape: "circle" },
		{ index: 1, kind: "existing", shape: "circle" },
		{ index: originalTarget, kind: "existing", shape: "circle" },
		{ index: 3, kind: "pull", shape: "square" },
		{ index: pullTip, kind: "pull", shape: "square" },
		{ index: 5, kind: "created", shape: "square", methods: ["rebase", "squash"] },
		{ index: 6, kind: "created", shape: "square", methods: ["rebase"] },
		{ index: 6, kind: "created", shape: "circle", methods: ["merge"] }
	];
	const commitColors: Record<CommitKind, { fill: string; stroke: string }> = {
		existing: { fill: "fill-background-default", stroke: "stroke-foreground-placeholder" },
		pull: { fill: "fill-background-default", stroke: "stroke-foreground-pull-branch" },
		created: {
			fill: "fill-foreground-created-commit",
			stroke: "stroke-foreground-created-commit"
		}
	};
	const commitLegend: { label: string; kind: CommitKind; shape: CommitShape }[] = [
		{ label: "Existing commits", kind: "existing", shape: "circle" },
		{ label: "Incoming commits", kind: "pull", shape: "square" },
		{ label: "Created by merge", kind: "created", shape: "square" }
	];

	const STEP = 26;
	const MARK_RADIUS = 4;
	const LANE = 6;
	const LANE_GAP = 28;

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

{#snippet commitMark(x: number, y: number, kind: CommitKind, shape: CommitShape, visible = true)}
	{@const { fill, stroke } = commitColors[kind]}
	{@const classes = ["graph-fade", fill, stroke]}
	{#if shape === "circle"}
		<circle
			cx={x}
			cy={y}
			r={MARK_RADIUS}
			class={classes}
			stroke-width="2"
			opacity={visible ? 1 : 0}
		/>
	{:else}
		<rect
			x={x - MARK_RADIUS}
			y={y - MARK_RADIUS}
			width={MARK_RADIUS * 2}
			height={MARK_RADIUS * 2}
			rx="1"
			class={classes}
			stroke-width="2"
			opacity={visible ? 1 : 0}
		/>
	{/if}
{/snippet}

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
				class="graph-label text-end typography-monospace-small wrap-anywhere text-foreground-target-branch"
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
				{#each commitMarks as { index, kind, shape, methods } (`${index}-${shape}`)}
					{@const { x, y } = point(commits[index])}
					{@render commitMark(x, y, kind, shape, !methods || methods.includes(method))}
				{/each}
			</svg>
			<span
				class="typography-monospace-small wrap-anywhere text-foreground-pull-branch"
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
				class="group/illustration relative grid w-full gap-md rounded-md border border-border-default px-sm pt-sm pb-2xl md:@narrow:grid-cols-[minmax(0,1fr)_1px_minmax(0,1fr)] md:@narrow:pb-sm"
			>
				{@render graph("Before", "manual")}
				<div
					aria-hidden="true"
					class="h-px self-stretch bg-border-default md:@narrow:h-auto"
				></div>
				{@render graph("After", draft.style, true)}
				<ul
					aria-label="Commit types"
					class="pointer-events-none absolute start-md bottom-sm m-0 flex max-w-[calc(100%-var(--spacing-2xl))] list-none flex-wrap gap-x-xs gap-y-2xs rounded-sm bg-background-inset/90 px-xs py-2xs typography-paragraph-small text-foreground-muted opacity-0 backdrop-blur-xs group-hover/illustration:opacity-100 motion-safe:transition-opacity motion-safe:duration-150"
				>
					{#each commitLegend as { label, kind, shape } (kind)}
						{@const markerShape =
							kind === "created" && draft.style === "merge" ? "circle" : shape}
						<li class="flex items-center gap-2xs">
							<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
								{@render commitMark(6, 6, kind, markerShape)}
							</svg>
							{label}
						</li>
					{/each}
				</ul>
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
		.graph-label {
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
