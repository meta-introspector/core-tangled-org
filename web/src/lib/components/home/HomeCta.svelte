<script lang="ts">
	import Halftone from "$lib/components/home/Halftone.svelte";
	import SignupForm from "$lib/components/home/SignupForm.svelte";
</script>

<section class="relative px-md pt-4xl pb-36 md:px-xl md:pt-5xl md:pb-48">
	<Halftone fade="up" class="inset-x-0 top-0 -bottom-120" />
	<div class="relative mx-auto flex max-w-medium flex-col items-center text-center">
		<h2 class="text-4xl font-bold text-foreground-default md:text-6xl">Come get tangled.</h2>
		<p class="mt-md typography-paragraph-large text-foreground-muted">
			Make an account in seconds, or bring the AT Protocol account you already have. We'll
			also keep you posted on what we're shipping.
		</p>
		<SignupForm class="mt-2xl max-w-narrow" />
	</div>
</section>
