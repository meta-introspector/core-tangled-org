<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import PullCommitListHeader from "$lib/components/repo/pulls/PullCommitListHeader.svelte";
	import PullCommitList from "$lib/components/repo/pulls/PullCommitList.svelte";
	import IterationCcw from "$icon/iteration-ccw";
	import Button from "$lib/components/ui/Button.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import type { CommitSummary } from "$lib/components/repo/types";
	import type { PullSubmission } from "$lib/api";

	type Props = ComponentProps<typeof PullCommitListHeader>;

	const commits: CommitSummary[] = [
		{
			hash: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
			shortHash: "d4e5f6a7",
			subject: "tidy diff toolbar spacing",
			body: "",
			authorName: "oppi",
			authorEmail: "oppi@example.test",
			when: "2026-08-20T15:00:00Z",
			changeId: "zsuskuln"
		},
		{
			hash: "c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2",
			shortHash: "c3d4e5f6",
			subject: "fix pierre hydrate leak on version switch",
			body: "reuses `{#key diff}` so the fill pool tears down cleanly.",
			authorName: "oppi",
			authorEmail: "oppi@example.test",
			when: "2026-08-20T14:30:00Z",
			changeId: "rlvkpxrz"
		},
		{
			hash: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
			shortHash: "b2c3d4e5",
			subject: "add interdiff change-id narrowing",
			body: "",
			authorName: "anirudh",
			authorEmail: "anirudh@example.test",
			when: "2026-08-19T11:00:00Z",
			changeId: "kkmtprmw"
		}
	];

	const versions: PullSubmission[] = [
		{
			head: "b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1",
			base: "fedcba9876543210fedcba9876543210fedcba98",
			createdAt: "2026-08-19T11:30:00Z"
		},
		{
			head: "d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3",
			base: "fedcba9876543210fedcba9876543210fedcba98",
			createdAt: "2026-08-20T15:30:00Z"
		}
	];

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullCommitListHeader",
		component: PullCommitListHeader,
		tags: ["autodocs"],
		args: { versions, commits, versionRange: { start: 1, end: 1 } }
	});
</script>

<script lang="ts">
	import type { Range } from "$lib/components/ui/RangeSelector.svelte";

	// the story is the owner: it holds the viewed range and only moves it when
	// `oncommitVersions` asks, same as the real page's confirmVersions
	let viewed = $state<Range>({ start: 1, end: 1 });
	let commits_ = $state(0);
	let showChangeIds = $state(true);
</script>

{#snippet frame(args: Props)}
	<Card padding="small" class="w-150 space-y-xs">
		<PullCommitListHeader {...args} />
	</Card>
{/snippet}

<Story name="Latest version selected">
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- a versionRange spanning more than one version renders the Interdiff tag -->
<Story name="Interdiff selected" args={{ versionRange: { start: 0, end: 1 } }}>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- the appview slots resubmit/approve buttons in here, next to the version list -->
<Story name="With actions slot">
	{#snippet template(args)}
		<Card padding="small" class="w-150 space-y-xs">
			<PullCommitListHeader {...args}>
				{#snippet actions()}
					<Button icon={IterationCcw} title="Resubmit pull request">Resubmit</Button>
				{/snippet}
			</PullCommitListHeader>
		</Card>
	{/snippet}
</Story>

<Story
	name="Single version"
	args={{ versions: versions.slice(1), versionRange: { start: 0, end: 0 } }}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<!-- two commits carrying one change id, so "Changes 2" and "Commits 3" differ -->
<Story
	name="Fewer changes than commits"
	args={{
		commits: [commits[0], { ...commits[1], changeId: commits[0].changeId }, commits[2]]
	}}
>
	{#snippet template(args)}
		{@render frame(args)}
	{/snippet}
</Story>

<Story name="Shared id toggle">
	{#snippet template(args)}
		<Card padding="small" class="w-150 space-y-xs">
			<PullCommitListHeader {...args} bind:showChangeIds />
			<PullCommitList
				commits={args.commits}
				selection={{ mode: "change", changeId: "", onselect: () => {} }}
				bind:showChangeIds
			/>
		</Card>
	{/snippet}
</Story>

<Story name="Interactive">
	{#snippet template(args)}
		<Card padding="small" class="w-150 space-y-xs">
			<PullCommitListHeader
				{...args}
				versionRange={viewed}
				oncommitVersions={(next) => {
					viewed = next;
					commits_++;
				}}
			/>
			<output class="typography-monospace-small">
				viewing v{viewed.start}{viewed.start === viewed.end ? "" : `..v${viewed.end}`} · {commits_}
				commit{commits_ === 1 ? "" : "s"}
			</output>
		</Card>
	{/snippet}
</Story>
