<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullVersionList from "$lib/components/repo/pulls/PullVersionList.svelte";
	import type { PullSubmission } from "$lib/api";

	const versions: PullSubmission[] = [
		{
			head: "456789abcdef0123456789abcdef0123456789ab",
			base: "fedcba9876543210fedcba9876543210fedcba98",
			createdAt: "2026-07-27T12:00:00Z"
		},
		{
			head: "89abcdef0123456789abcdef0123456789abcdef",
			base: "fedcba9876543210fedcba9876543210fedcba98",
			createdAt: "2026-07-27T18:40:00Z"
		},
		{
			head: "0123456789abcdef0123456789abcdef01234567",
			base: "cba9876543210fedcba9876543210fedcba98765",
			createdAt: "2026-07-28T09:30:00Z"
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullVersionList",
		component: PullVersionList,
		tags: ["autodocs"],
		args: { versions, range: { start: 2, end: 2 } }
	});
</script>

<script lang="ts">
	import type { Range } from "$lib/components/ui/RangeSelector.svelte";

	// the story is the owner: it holds the viewed range and only moves it when `oncommit` asks.
	// the trigger tracks the pending selection, so it changes before this does
	let viewed = $state<Range>({ start: 2, end: 2 });
	let commits = $state(0);

	const show = ({ start, end }: Range) => (start === end ? `v${start}` : `v${start}..v${end}`);
</script>

<Story name="VersionSelector">
	{#snippet template(args)}
		<div class="flex items-start gap-4 bg-background-default p-4">
			<PullVersionList
				{...args}
				range={viewed}
				oncommit={(next) => {
					viewed = next;
					commits++;
				}}
			/>
			<output class="typography-monospace-regular">
				viewing {show(viewed)} · {commits} commit{commits === 1 ? "" : "s"}
			</output>
		</div>
	{/snippet}
</Story>

<!-- what a caller seeding from the URL looks like: opens already spanning every version.
     no owner here, so Compare Versions snaps the label back -- that's the range being
     declined, not a bug -->
<Story name="Seeded" args={{ range: { start: 0, end: 2 } }} />

<!-- one version, so the label can only ever read v0 -->
<Story
	name="SingleVersion"
	args={{ versions: versions.slice(0, 1), range: { start: 0, end: 0 } }}
/>
