<script lang="ts">
	import LoaderCircle from "$icon/loader-circle";

	interface Props {
		class?: string;
	}

	let { class: className = "size-4" }: Props = $props();
</script>

<LoaderCircle class={`${className} animate-spin`} aria-hidden="true" />
