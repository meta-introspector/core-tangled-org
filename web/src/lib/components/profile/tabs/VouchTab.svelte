<script lang="ts">
	import VouchCard from "../VouchCard.svelte";
	import Section from "$lib/components/ui/Section.svelte";
	import type { VouchData } from "../types";

	interface Props {
		initial: VouchData[];
		isSelf: boolean;
		profileHandle: string;
	}

	let { initial, isSelf, profileHandle }: Props = $props();

	const profileLabel = $derived(isSelf ? "you" : profileHandle);
</script>

<Section
	title="Vouches"
	empty={initial.length === 0}
	emptyMessage="No vouches yet."
	listClass="relative ml-5 flex flex-col gap-6 border border-transparent px-4"
>
	<div class="absolute inset-y-8 z-0 w-0.5 bg-border-default"></div>
	{#each initial as vouch (vouch.uri)}
		<VouchCard {vouch} {profileLabel} />
	{/each}
</Section>
