<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ReviewComment from "$lib/components/repo/pulls/PullReviewComment.svelte";
	import { sampleComments, sampleMarkup } from "$fixtures/comments";

	const { byjp, samuel } = sampleComments;

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullReviewComment",
		component: ReviewComment,
		tags: ["autodocs"],
		args: {
			comment: byjp,
			active: false,
			markup: sampleMarkup,
			onedit: async () => {}
		}
	});
</script>

<Story name="Comment">
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Active Comment" args={{ comment: samuel, active: true }}>
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<ReviewComment {...args} />
		</div>
	{/snippet}
</Story>
