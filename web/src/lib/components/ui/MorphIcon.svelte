<script lang="ts">
	import { MorphIcon as Morph, type IconInput, type MorphIconProps } from "morphicons/svelte";

	interface Props {
		icon: IconInput;
		spring?: MorphIconProps["spring"];
		label?: string;
		class?: string;
	}

	let { icon, spring = "snappy", label, class: className }: Props = $props();
</script>

<Morph {icon} {spring} {label} class={className} reducedMotion="user" strokeWidth={2} />
