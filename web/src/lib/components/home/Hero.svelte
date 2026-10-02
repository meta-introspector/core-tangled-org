<script lang="ts">
	import Pause from "$icon/pause";
	import Play from "$icon/play";
	import Button from "$lib/components/ui/Button.svelte";
	import CircularTimeline from "$lib/components/home/CircularTimeline.svelte";
	import SignupForm from "$lib/components/home/SignupForm.svelte";
	import { timelineFeed } from "$lib/components/home/content";
	import type * as ShTangledFeedGetTimeline from "$lib/api/lexicons/types/sh/tangled/feed/getTimeline";

	let { feed = timelineFeed }: { feed?: ShTangledFeedGetTimeline.$output["feed"] } = $props();

	let copy = $state<HTMLDivElement>();
	let paused = $state(false);
</script>

<section class="relative overflow-hidden pb-36">
	<div class="relative flex h-svh min-h-152 flex-col items-center pt-[clamp(6rem,18svh,11rem)]">
		<CircularTimeline {feed} {paused} clear={copy} class="absolute inset-0" />

		<div
			bind:this={copy}
			class="relative mb-2xl flex max-w-wide flex-col items-center px-md text-center"
		>
			<div
				class="pointer-events-none absolute -inset-x-96 -inset-y-56 bg-[radial-gradient(closest-side,var(--color-background-canvas)_35%,transparent)]"
				aria-hidden="true"
			></div>
			<h1 class="relative text-5xl font-bold text-foreground-default md:text-7xl">
				Hack it
				<span
					class="mx-auto mt-xs block w-fit -rotate-1 rounded-2xl bg-background-muted px-md pb-xs text-foreground-default md:mt-sm"
				>
					together.
				</span>
			</h1>

			<p
				class="relative mt-xl max-w-medium typography-paragraph-large text-foreground-muted md:text-lg"
			>
				An open-source code forge on AT Protocol. Self-host it, extend it, and build it with
				the people you trust.
			</p>

			<SignupForm class="relative mt-2xl max-w-narrow" />
		</div>
		<Button
			variant="ghost"
			size="small"
			icon={paused ? Play : Pause}
			aria-label={paused ? "Play the timeline" : "Pause the timeline"}
			class="absolute right-md bottom-md z-10 text-foreground-subtle opacity-60 transition-opacity hover:text-foreground-muted hover:opacity-100 focus-visible:opacity-100 motion-reduce:hidden"
			onclick={() => (paused = !paused)}
		/>
	</div>
</section>
