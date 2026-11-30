<script lang="ts">
	import type { ClassValue } from "svelte/elements";
	import Spinner from "$icon/spinner";

	interface Props {
		class?: ClassValue | null;
	}

	let { class: className = "size-4" }: Props = $props();
</script>

<Spinner class={[className, "animate-spin"]} aria-hidden="true" />
