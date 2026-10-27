<script lang="ts">
	import { untrack, type ComponentProps } from "svelte";
	import PullDiscussion from "#lib/components/repo/pulls/PullDiscussion.svelte";
	import type { CommentView } from "#lib/components/comment/comments.ts";
	import Button from "#lib/components/ui/Button.svelte";

	type Props = Omit<ComponentProps<typeof PullDiscussion>, "comments"> & {
		comments: CommentView[];
		create: (n: number) => CommentView;
	};

	let { comments: initial, create, ...rest }: Props = $props();

	let comments = $state(untrack(() => initial));
	let count = 0;

	const add = () => {
		count += 1;
		comments = [...comments, create(count)];
	};
</script>

<div class="flex w-160 flex-col gap-xs">
	<Button onclick={add}>Add comment</Button>
	<div class="flex h-120 flex-col-reverse overflow-y-auto bg-background-default">
		<div aria-hidden="true" class="flex-1"></div>
		<PullDiscussion {...rest} {comments} />
	</div>
</div>
