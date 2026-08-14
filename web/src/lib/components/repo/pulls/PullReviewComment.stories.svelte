<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ReviewComment from "./PullReviewComment.svelte";
	import { sampleComments } from "$lib/components/comment/sampleComments";

	const { byjp, samuel } = sampleComments;

	const { Story } = defineMeta({
		title: "Pull/ReviewComment",
		component: ReviewComment,
		tags: ["autodocs"],
		args: {
			comment: byjp,
			active: false
		}
	});
</script>

<Story name="Comment">
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-4">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Active Comment" args={{ comment: samuel, active: true }}>
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-4">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>
