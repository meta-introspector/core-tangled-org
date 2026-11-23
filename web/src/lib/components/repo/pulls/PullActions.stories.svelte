<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullActions from "#lib/components/repo/pulls/PullActions.svelte";
	import type { TicketState } from "#lib/api/records.ts";

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullActions",
		component: PullActions,
		tags: ["autodocs"],
		args: {
			pullState: "open" as TicketState,
			canChangeState: true,
			canMerge: true
		}
	});
</script>

<script lang="ts">
	import type { MergeStyle } from "#lib/components/repo/pulls/PullActions.svelte";

	// the story is the owner: it holds the pull's state and only moves it when a
	// callback fires, same shape as the real page's setStatus/doMerge actions
	let pullState = $state<TicketState>("open");
	let calls = $state<string[]>([]);
</script>

<Story name="Open, can close">
	{#snippet template(args)}
		<div class="w-100 bg-background-default p-md">
			<PullActions {...args} canMerge={false} />
		</div>
	{/snippet}
</Story>

<Story name="Open, can merge (rebase armed)" />

<!-- the merge check found conflicts, so the merge is blocked -->
<Story name="Merge conflict blocks rebase" args={{ conflicted: true }} />

<!-- the mirror hasn't fetched the fork's head yet, so the rebase waits and the check retries -->
<Story name="Waiting for the mirror" args={{ waitingForMirror: "waiting" }} />

<Story name="Mirror still behind after retries" args={{ waitingForMirror: "stalled" }} />

<Story name="Loading" args={{ loading: true }} />

<Story name="Error" args={{ error: "Merge failed: 3 files conflict with the target branch." }} />

<Story name="Closed, can reopen" args={{ pullState: "closed" as TicketState, canMerge: false }} />

<Story
	name="Closed, can reopen and delete branch"
	args={{ pullState: "closed" as TicketState, canMerge: false, canDeleteBranch: true }}
>
	{#snippet template(args)}
		<div class="flex bg-background-default p-md">
			<div class="ml-auto flex flex-col items-end gap-xs">
				<PullActions {...args} />
			</div>
		</div>
	{/snippet}
</Story>

<!-- merged pulls show neither Close/Reopen nor the merge split button -->
<Story
	name="Merged"
	args={{ pullState: "completed" as TicketState, canChangeState: false, canMerge: false }}
/>

<!-- the source branch is still around and the viewer may push to it -->
<Story
	name="Merged, can delete branch"
	args={{
		pullState: "completed" as TicketState,
		canChangeState: false,
		canMerge: false,
		canDeleteBranch: true
	}}
/>

<Story name="Read-only viewer" args={{ canChangeState: false, canMerge: false }} />

<Story name="Interactive">
	{#snippet template(args)}
		<div class="w-100 space-y-xs bg-background-default p-md">
			<PullActions
				{...args}
				{pullState}
				onChangeState={(next) => {
					pullState = next;
					calls.push(`state -> ${next}`);
				}}
				onMerge={(style: MergeStyle) => {
					pullState = "completed";
					calls.push(`merge (${style})`);
				}}
			/>
			<output class="block space-y-2xs typography-monospace-small">
				{#each calls as call, i (i)}
					<p>{call}</p>
				{/each}
			</output>
		</div>
	{/snippet}
</Story>
