<script module lang="ts">
	let played = false;
</script>

<script lang="ts">
	import { play } from "cuelume";
	import { IsInViewport, useEventListener, useInterval } from "runed";
	import { untrack } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import PullCommitList from "#lib/components/repo/pulls/PullCommitList.svelte";
	import PullCommitListHeader from "#lib/components/repo/pulls/PullCommitListHeader.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import type { Range } from "#lib/components/ui/RangeSelector.svelte";
	import type { PullSubmission } from "#lib/api/index.ts";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	interface Props {
		revisions: CommitSummary[][];
		versions: PullSubmission[];
		interval?: number;
		class?: string;
	}

	let { revisions, versions, interval = 500, class: className = "" }: Props = $props();

	const HOUR = 60 * 60_000;
	const REVIEW_GAP = 3 * HOUR;
	const COMMIT_GAP = 7 * 60_000;

	let count = $state(played ? Infinity : 1);
	let showChangeIds = $state(true);

	const latest = untrack(() => versions.length - 1);
	let versionRange = $state<Range>({ start: latest, end: latest });
	const isInterdiff = $derived(versionRange.start !== versionRange.end);
	let changeId = $state("");
	let commitRange = $state<Range>({ start: 0, end: 1 });
	let commitWhole = $state(false);

	const commits = $derived(revisions[versionRange.end] ?? []);

	const pushedAt = (v: number) => Date.now() - (versions.length - 1 - v) * REVIEW_GAP;
	const stamped = $derived.by(() => {
		const pushed = pushedAt(versionRange.end);
		return commits.map((commit, i) => ({
			...commit,
			when: new Date(pushed - (commits.length - i) * COMMIT_GAP).toISOString()
		}));
	});
	const stampedVersions = $derived(
		versions.map((version, v) => ({
			...version,
			createdAt: new Date(pushedAt(v)).toISOString()
		}))
	);
	const rows = $derived(stamped.slice(0, Math.min(count, commits.length)).reverse());

	const settle = () => (count = commits.length);

	const builder = useInterval(() => interval, {
		immediate: false,
		callback: () => {
			count += 1;
			if (count >= commits.length) builder.pause();
		}
	});

	let root = $state<HTMLDivElement>();
	const visible = new IsInViewport(() => root, { threshold: 0.5 });
	$effect(() => {
		if (prefersReducedMotion.current) {
			settle();
			return;
		}
		if (!visible.current || played) return;
		played = true;
		builder.resume();
	});

	useEventListener(
		() => root,
		"click",
		() => play("type", { theme: "press" })
	);
</script>

<div bind:this={root} class="w-full {className}">
	<Card
		padding="small"
		class="space-y-xs rounded-[calc(var(--radius-md)+var(--spacing-xs)+1px)] shadow-regular"
	>
		<PullCommitListHeader
			versions={stampedVersions}
			commits={rows}
			{versionRange}
			bind:showChangeIds
			oncommitVersions={(next) => {
				versionRange = next;
				if (next.start !== next.end) settle();
				changeId = "";
			}}
		/>
		{#if isInterdiff}
			<PullCommitList
				commits={rows}
				bind:showChangeIds
				selection={{ mode: "change", changeId, onselect: (id) => (changeId = id) }}
			/>
		{:else}
			{#key count}
				<div
					class="motion-safe:[&_[data-index]:first-child>*]:animate-stack-pop motion-safe:[&_[data-index]:not(:first-child)>*]:animate-stack-shift"
				>
					<PullCommitList
						commits={rows}
						bind:showChangeIds
						selection={{
							mode: "range",
							range: commitRange,
							whole: commitWhole,
							oncommit: (next, whole) => {
								settle();
								commitRange = next;
								commitWhole = whole;
							}
						}}
					/>
				</div>
			{/key}
		{/if}
	</Card>
</div>
