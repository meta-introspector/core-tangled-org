<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import PullCommitListHeader from "#lib/components/repo/pulls/PullCommitListHeader.svelte";
	import IterationCcw from "$icon/iteration-ccw";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { commitRows } from "#fixtures/pullCommitRows.ts";
	import type { PullSubmission } from "#lib/api/index.ts";

	type Props = ComponentProps<typeof PullCommitListHeader>;

	const commits = commitRows.slice(0, 3);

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
	import type { Range } from "#lib/components/ui/RangeSelector.svelte";

	// the story is the owner: it holds the viewed range and only moves it when
	// `oncommitVersions` asks, same as the real page's confirmVersions
	let viewed = $state<Range>({ start: 1, end: 1 });
	let commits_ = $state(0);
</script>

{#snippet frame(args: Props)}
	<Card padding="small" class="w-150 space-y-xs">
		<PullCommitListHeader {...args} />
	</Card>
{/snippet}

<Story name="Latest version selected" template={frame} />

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
	template={frame}
/>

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
