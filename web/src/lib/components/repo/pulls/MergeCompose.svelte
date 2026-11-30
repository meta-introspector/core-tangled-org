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
			heading: "Merge",
			description: "Join the branches with a merge commit",
			action: "Create a merge commit"
		},
		{
			style: "rebase",
			heading: "Rebase",
			description: "Replay each commit onto the target branch",
			action: "Rebase and merge"
		},
		{
			style: "squash",
			heading: "Squash",
			description: "Combine all commits into one",
			action: "Squash and merge"
		},
		{
			style: "manual",
			heading: "Manual",
			description: "Mark as merged without touching git",
			action: "Mark as merged"
		}
	];

	export const mergeAction = (style: MergeStyle) =>
		MERGE_STYLES.find((option) => option.style === style)?.action;

	type Commit = {
		col: number;
		branch?: number;
		rect?: boolean;
		filled?: boolean;
		highlighted?: boolean;
	};
	type Graph = { commits: Commit[]; edges: [number, number][]; target: number; pr: number };

	const BEFORE: Graph = {
		commits: [
			{ col: 0 },
			{ col: 1 },
			{ col: 2 },
			{ col: 2, branch: 1, rect: true },
			{ col: 3, branch: 1, rect: true }
		],
		edges: [
			[0, 1],
			[1, 2],
			[1, 3],
			[3, 4]
		],
		target: 2,
		pr: 4
	};

	const AFTER: Record<MergeStyle, Graph> = {
		merge: {
			commits: [...BEFORE.commits, { col: 4, highlighted: true }],
			edges: [...BEFORE.edges, [2, 5], [4, 5]],
			target: 5,
			pr: 4
		},
		rebase: {
			commits: [
				...BEFORE.commits,
				{ col: 3, rect: true, highlighted: true },
				{ col: 4, rect: true, highlighted: true }
			],
			edges: [...BEFORE.edges, [2, 5], [5, 6]],
			target: 6,
			pr: 4
		},
		squash: {
			commits: [...BEFORE.commits, { col: 3, rect: true, highlighted: true }],
			edges: [...BEFORE.edges, [2, 5]],
			target: 5,
			pr: 4
		},
		manual: BEFORE
	};

	const STEP = 32;
	const R = 5;
	const LANE = 100;
	const LANE_GAP = 28;
	const point = (commit: Commit) => ({
		x: LANE + (commit.branch ?? 0) * LANE_GAP,
		y: 12 + (4 - commit.col) * STEP
	});

	const styleTab = tv({
		base: "group flex flex-1 flex-col gap-1 rounded-md p-3 text-left disabled:cursor-not-allowed disabled:opacity-50 disabled:hover:bg-transparent",
		variants: {
			active: {
				true: "cursor-default border border-border-default bg-background-default shadow-xs",
				false: "cursor-pointer border border-transparent hover:bg-background-default/60"
			}
		}
	});
</script>

<script lang="ts">
	import GitMerge from "$icon/git-merge";
	import Button from "#lib/components/ui/Button.svelte";
	import StepMarker from "#lib/components/ui/StepMarker.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Textarea from "#lib/components/ui/Textarea.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";

	interface Props {
		draft: MergeDraft;
		targetBranch: string;
		pullId: string;
		onMerge?: (style: MergeCommitInput["style"]) => void;
		onMarkMerged?: () => void;
		oncancel?: () => void;
		loading?: boolean;
		error?: string;
	}

	let {
		draft,
		targetBranch,
		pullId,
		onMerge,
		onMarkMerged,
		oncancel,
		loading = false,
		error
	}: Props = $props();

	const submit = () => {
		const style = draft.confirm();
		if (style === "manual") onMarkMerged?.();
		else onMerge?.(style);
	};
</script>

{#snippet graph(caption: string, { commits, edges, target, pr }: Graph)}
	<figure class="m-0 flex w-55 shrink-0 flex-col gap-2xs">
		<figcaption class="typography-paragraph-small text-foreground-muted">{caption}</figcaption>
		<svg
			width="120"
			height="152"
			viewBox="58 0 120 152"
			class="mx-auto shrink-0 overflow-visible"
			aria-hidden="true"
		>
			{#each edges as [from, to] (`${from}-${to}`)}
				{@const a = point(commits[from])}
				{@const b = point(commits[to])}
				<path
					d="M {a.x} {a.y} C {a.x} {b.y}, {b.x} {a.y}, {b.x} {b.y}"
					fill="none"
					class="stroke-border-strong"
					stroke-width="2"
				/>
			{/each}
			<g stroke-width="2" paint-order="stroke">
				{#each commits as commit, i (i)}
					{@const { x, y } = point(commit)}
					{@const shape =
						(commit.filled ?? true)
							? commit.highlighted
								? "fill-foreground-info stroke-foreground-info"
								: "fill-foreground-muted stroke-foreground-muted"
							: commit.highlighted
								? "fill-[color-mix(in_oklab,var(--color-foreground-info)_50%,var(--color-background-default))] stroke-foreground-info"
								: "fill-[color-mix(in_oklab,var(--color-foreground-muted)_50%,var(--color-background-default))] stroke-foreground-muted"}
					{#if commit.rect}
						<rect
							x={x - R}
							y={y - R}
							width={R * 2}
							height={R * 2}
							rx="1"
							class={shape}
						/>
					{:else}
						<circle cx={x} cy={y} r={R} class={shape} />
					{/if}
				{/each}
			</g>
			{#each [{ at: target, text: targetBranch, side: -1 }, { at: pr, text: `pr-${pullId}`, side: 1 }] as label (label.text)}
				{@const { x, y } = point(commits[label.at])}
				<text
					x={x + label.side * (R + 6)}
					{y}
					text-anchor={label.side < 0 ? "end" : "start"}
					dominant-baseline="central"
					class="fill-foreground-default font-mono text-xs">{label.text}</text
				>
			{/each}
		</svg>
	</figure>
{/snippet}

<div class="flex flex-col gap-md">
	<div class="flex flex-col pl-xl">
		<section class="relative flex flex-col gap-sm border-l border-border-default pb-3xl pl-xl">
			<StepMarker class="absolute top-0 -left-3">1</StepMarker>
			<h3 class="my-none typography-paragraph-large font-medium text-foreground-default">
				Style
			</h3>
			<div
				class="flex flex-col gap-1 rounded-[calc(var(--radius-md)+var(--spacing)*1.5+1px)] border border-border-default bg-background-subtle p-1.5 md:flex-row"
			>
				{#each MERGE_STYLES as option (option.style)}
					<button
						type="button"
						disabled={option.style !== "manual" && !!draft.blockedReason()}
						class={styleTab({ active: draft.style === option.style })}
						onclick={() => (draft.style = option.style)}
						data-testid="mergeStyle"
						data-style={option.style}
					>
						<span class="typography-paragraph-small font-medium text-foreground-default"
							>{option.heading}</span
						><span class="typography-paragraph-small text-foreground-muted"
							>{option.description}</span
						>
					</button>
				{/each}
			</div>
			{#if draft.blockedReason()}
				<p class="typography-paragraph-small text-foreground-muted">
					{draft.blockedReason()}
				</p>
			{/if}
			<div
				class="flex w-fit max-w-full gap-md overflow-x-auto rounded-md border border-border-default p-sm"
			>
				{@render graph("Before", BEFORE)}
				{@render graph("After", AFTER[draft.style])}
			</div>
		</section>

		<section
			class="relative flex flex-col gap-sm border-l border-border-default pl-xl [border-image:linear-gradient(var(--color-border-default),transparent)_1]"
		>
			<StepMarker class="absolute top-0 -left-3">2</StepMarker>
			<h3 class="my-none typography-paragraph-large font-medium text-foreground-default">
				Details
			</h3>
			<div class="grid grid-cols-1">
				<div
					class={["[grid-area:1/1]", draft.style !== "rebase" && "invisible"]}
					inert={draft.style !== "rebase"}
				>
					<p>No extra configration on rebase are supported yet.</p>
				</div>
				<div
					class={["[grid-area:1/1]", draft.style !== "merge" && "invisible"]}
					inert={draft.style !== "merge"}
				>
					<Field label="Commit message">
						{#snippet children({ id })}
							<Textarea
								{id}
								class="w-full max-w-[72ch] font-mono"
								name="message"
								rows={6}
								bind:value={draft.mergeMessage}
							/>
						{/snippet}
					</Field>
				</div>
				<div
					class={["[grid-area:1/1]", draft.style !== "squash" && "invisible"]}
					inert={draft.style !== "squash"}
				>
					<Field label="Commit message">
						{#snippet children({ id })}
							<Textarea
								{id}
								class="w-full max-w-[72ch] font-mono"
								name="message"
								rows={6}
								bind:value={draft.squashMessage}
							/>
						{/snippet}
					</Field>
				</div>
				<div
					class={["[grid-area:1/1]", draft.style !== "manual" && "invisible"]}
					inert={draft.style !== "manual"}
				>
					<p>Merge the PR from local git and push.</p>
				</div>
			</div>
		</section>
	</div>

	<ErrorAlert label={error} />
	<div class="flex items-center justify-end gap-xs">
		<Button disabled={loading} onclick={oncancel}>Cancel</Button>
		<Button
			variant="primary"
			icon={GitMerge}
			{loading}
			onclick={submit}
			data-testid="mergeSubmit">{mergeAction(draft.style)}</Button
		>
	</div>
</div>
