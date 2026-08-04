<script lang="ts">
	interface Props {
		class?: string;
	}

	let { class: className = "" }: Props = $props();
</script>

<hr class="border-none bg-border-default w-full min-h-px {className}" />
