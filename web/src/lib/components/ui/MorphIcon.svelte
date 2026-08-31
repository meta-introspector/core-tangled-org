<script lang="ts">
	// the only file that imports morphicons. it is a young package, so keeping the
	// whole third-party surface behind one wrapper means swapping it later is one
	// file, not a sweep across every morph in the app.
	import { MorphIcon as Morph, type IconInput, type MorphIconProps } from "morphicons/svelte";

	interface Props {
		icon: IconInput;
		spring?: MorphIconProps["spring"];
		/** names the icon for screen readers; without it the svg is decorative */
		label?: string;
		class?: string;
	}

	let { icon, spring = "snappy", label, class: className }: Props = $props();
</script>

<Morph {icon} {spring} {label} class={className} reducedMotion="user" strokeWidth={2} />
