<script lang="ts">
	import Skeleton from "boneyard-js/svelte";
	import type { Snippet } from "svelte";

	interface Props {
		name: string;
		class?: string;
		children: Snippet;
	}

	let { name, class: className, children }: Props = $props();
</script>

<Skeleton
	{name}
	loading={false}
	class={className}
	snapshotConfig={{
		captureBorders: true,
		surfaceTokens: ["default", "subtle", "inset", "canvas", "strong"]
	}}
>
	{@render children()}
</Skeleton>
