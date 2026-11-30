<script lang="ts">
	interface Props {
		orientation?: "horizontal" | "vertical";
		class?: string;
	}

	let { orientation = "horizontal", class: className }: Props = $props();
</script>

{#if orientation === "vertical"}
	<hr
		aria-orientation="vertical"
		class="h-auto min-w-px self-stretch rounded-md border-none bg-border-default {className}"
	/>
{:else}
	<hr class="min-h-px w-full border-none bg-border-default {className}" />
{/if}
