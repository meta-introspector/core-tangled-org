<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullReviewCommentForm from "$lib/components/repo/pulls/PullReviewCommentForm.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullReviewCommentForm",
		component: PullReviewCommentForm,
		tags: ["autodocs"],
		args: {
			currentCommit: "9a925efef6a0e6dfcd2d4317b4a1eee8752928b8",
			onsubmit: () => {}
		}
	});
</script>

<script lang="ts">
	let submitted = $state<string[]>([]);
</script>

<Story name="ReviewCommentForm">
	{#snippet template(args)}
		<div class="w-75 space-y-2 bg-background-default p-4">
			<PullReviewCommentForm
				{...args}
				onsubmit={(body, commit) => {
					submitted.push(commit ? `${body} @${commit.slice(0, 8)}` : body);
				}}
			/>
			<output class="block space-y-1">
				{#each submitted as body, i (i)}
					<p>{body}</p>
				{/each}
			</output>
		</div>
	{/snippet}
</Story>

<Story name="Failing">
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-4">
			<PullReviewCommentForm
				{...args}
				onsubmit={() => {
					throw new Error("nope");
				}}
			/>
		</div>
	{/snippet}
</Story>

<Story name="Disabled" args={{ disabled: true }} />
