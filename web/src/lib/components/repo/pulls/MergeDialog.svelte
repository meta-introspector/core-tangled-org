<script lang="ts">
	import type { ComponentProps } from "svelte";
	import GitMerge from "$icon/git-merge";
	import MergeCompose from "#lib/components/repo/pulls/MergeCompose.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";

	type Props = Omit<ComponentProps<typeof MergeCompose>, "oncancel"> & { open?: boolean };

	let { open = $bindable(false), ...props }: Props = $props();
</script>

<Modal
	bind:open
	title="Merge pull request"
	titleIcon={GitMerge}
	size="wider"
	drawer={false}
	class="merge-dialog max-w-[calc(100%-1rem)]"
>
	<Separator />
	<MergeCompose {...props} oncancel={() => (open = false)} />
</Modal>

<style>
	:global(.merge-dialog) {
		--merge-dialog-top: 1rem;
		inset-block-start: var(--merge-dialog-top);
		inset-block-end: auto;
		margin-block: 0;
		max-block-size: calc(100dvh - var(--merge-dialog-top) - 1rem);
		transform-origin: top center;
	}

	@media (width >= 48rem) {
		:global(.merge-dialog) {
			--merge-dialog-top: clamp(1rem, 100dvh - 42rem, 200px);
		}
	}
</style>
