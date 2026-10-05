<script lang="ts">
	import { ElementSize } from "runed";
	import SignupForm from "$lib/components/home/SignupForm.svelte";
	import { litSphere } from "$lib/components/home/halftone";

	const SPHERE = { top: 32, min: 560, share: 0.7, light: { x: 0, y: 0.45, z: 0.89 } };

	let stage = $state<HTMLElement>();
	const size = new ElementSize(() => stage);

	const radius = $derived(Math.max(size.width * SPHERE.share, SPHERE.min));
	const height = $derived(SPHERE.top + 2 * radius);
	const sphere = $derived.by(() => {
		if (!size.width) return "";
		const center = { x: size.width / 2, y: SPHERE.top + radius };
		return litSphere(size.width, height, center, radius, SPHERE.light);
	});
</script>

<section bind:this={stage} class="relative px-md pt-44 pb-36 md:pt-56 md:pb-56">
	<svg
		width={size.width}
		{height}
		class="pointer-events-none absolute top-0 left-0 opacity-20"
		aria-hidden="true"
	>
		<path d={sphere} class="fill-border-strong" />
	</svg>
	<div class="relative mx-auto flex max-w-medium flex-col items-center text-center">
		<div
			class="pointer-events-none absolute -inset-x-48 -inset-y-32 bg-[radial-gradient(closest-side,var(--color-background-canvas)_35%,transparent)]"
			aria-hidden="true"
		></div>
		<h2 class="relative text-4xl font-bold text-foreground-default md:text-6xl">
			Come get tangled
		</h2>
		<p class="relative mt-md typography-paragraph-large text-foreground-muted">
			Host an account with us, or bring your own AT Protocol account.
		</p>
		<SignupForm class="relative mt-2xl max-w-narrow" />
	</div>
</section>
