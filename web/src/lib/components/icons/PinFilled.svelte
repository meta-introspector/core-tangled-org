<script lang="ts">
	import type { SVGAttributes } from "svelte/elements";

	let { class: className = "size-4", ...rest }: SVGAttributes<SVGSVGElement> = $props();
</script>

<svg
	xmlns="http://www.w3.org/2000/svg"
	role="img"
	width="1.2em"
	height="1.2em"
	viewBox="0 0 24 24"
	class={className}
	{...rest}
>
	<title>Pin filled</title>
	<g stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="2">
		<path d="M12 17v5" fill="none" />
		<path
			d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4a1 1 0 0 1 1 1z"
			fill="currentColor"
		/>
	</g>
</svg>
