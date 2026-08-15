<script lang="ts">
	// a neutral placeholder that pulses, used to reserve a control's space while data loads, so
	// tabs fill in without a spinner or a bounding-box shift. the caller sets size and rounding
	// through `class` (for example "h-4.5 w-8.25 rounded-full").
	interface Props {
		class?: string;
	}

	let { class: className = "" }: Props = $props();
</script>

<span class="block animate-pulse bg-background-muted {className}" aria-hidden="true"></span>
