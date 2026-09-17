<script lang="ts">
	import Bones from "$lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesCount from "$lib/bones/bones-loadingprimitives--count.bones.json";
	import { formatCount } from "$lib/format";

	interface Props {
		count: number | Promise<number | undefined>;
		class?: string;
	}

	let { count, class: className }: Props = $props();

	const immediate = $derived(typeof count === "number" ? count : undefined);

	let resolved = $state<number | undefined>(undefined);
	let arrived = $state(false);

	$effect(() => {
		if (typeof count === "number") return;
		let active = true;
		void Promise.resolve(count)
			.then((value) => {
				if (!active) return;
				resolved = value;
				arrived = true;
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});

	const shown = $derived(immediate ?? resolved);
	const pending = $derived(immediate === undefined && !arrived);
</script>

{#if pending}
	<Bones
		capture={bonesLoadingprimitivesCount}
		class="inline-block h-5 w-8 overflow-hidden {className}"
	/>
{:else if shown}
	<span class={className}>{formatCount(shown)}</span>
{/if}
