<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { sampleComments, sampleMarkup } from "$lib/components/comment/sampleComments";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import PullComment from "./PullComment.svelte";
	import type { ComponentProps } from "svelte";

	type Args = ComponentProps<typeof PullComment>;

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullComment",
		component: PullComment,
		tags: ["autodocs"],
		args: {
			comment: sampleComments.byjp,
			subjectUri: "at://did:plc:bob/sh.tangled.pull/123",
			markup: sampleMarkup
		}
	});
</script>

<!-- the rail indents its comment gutter, so the component's own -ml-4 has room -->
{#snippet comment(args: Args)}
	<div class="w-104 max-w-full pl-10">
		<MockAuthProvider>
			<PullComment {...args} />
		</MockAuthProvider>
	</div>
{/snippet}

<Story name="Default">
	{#snippet template(args)}{@render comment(args)}{/snippet}
</Story>

<!-- authored by the mock viewer: the pencil and trash appear on hover -->
<Story name="Own comment" args={{ comment: sampleComments.mine }}>
	{#snippet template(args)}{@render comment(args)}{/snippet}
</Story>

<Story
	name="Edited"
	args={{ comment: { ...sampleComments.cam, editedAt: "2024-10-04T09:00:00Z" } }}
>
	{#snippet template(args)}{@render comment(args)}{/snippet}
</Story>

<Story name="Deleted" args={{ comment: { ...sampleComments.moth, deleted: true } }}>
	{#snippet template(args)}{@render comment(args)}{/snippet}
</Story>
