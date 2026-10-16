<script lang="ts">
	import Pause from "$icon/pause";
	import Play from "$icon/play";
	import Button from "#lib/components/ui/Button.svelte";
	import CircularTimeline from "#lib/components/home/CircularTimeline.svelte";
	import SignupForm from "#lib/components/home/SignupForm.svelte";
	import Sticker from "#lib/components/home/Sticker.svelte";
	import { timelineFeed } from "#lib/components/home/content.ts";
	import type * as OrgTangledFeedGetTimeline from "#lib/api/lexicons/types/org/tangled/feed/getTimeline.ts";

	let { feed = timelineFeed }: { feed?: OrgTangledFeedGetTimeline.$output["feed"] } = $props();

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
				Tightly-knit
				<Sticker
					tone="soft"
					rotate={-2}
					class="mx-auto mt-xs flex w-fit pb-xs text-5xl md:mt-sm md:text-7xl"
				>
					social coding
				</Sticker>
			</h1>

			<p
				class="relative mt-xl max-w-medium typography-paragraph-large font-medium text-foreground-default md:text-lg"
			>
				The next-generation social coding platform.
			</p>
			<p
				class="relative mt-sm max-w-medium typography-paragraph-large text-foreground-muted md:text-lg"
			>
				We envision a place where developers have ownership of their code, communities can
				freely self-govern and most importantly, coding can be social and fun again.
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
