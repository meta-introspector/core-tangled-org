<!-- eslint-disable svelte/no-navigation-without-resolve -- external docs and repos -->
<script lang="ts">
	import ArrowRight from "$icon/arrow-right";
	import Corners from "$lib/components/home/Corners.svelte";
	import DollyEditor from "$lib/components/home/DollyEditor.svelte";
	import SectionHeader from "$lib/components/home/SectionHeader.svelte";
	import Sticker from "$lib/components/home/Sticker.svelte";
	import Card from "$lib/components/ui/Card.svelte";

	const MONOREPO = "https://tangled.org/@tangled.org/core";
	const CARD =
		"relative flex flex-1 flex-col gap-sm overflow-visible border-border-strong p-md typography-paragraph-regular text-foreground-muted md:p-lg";
	const TITLE = "text-lg font-semibold text-foreground-default md:text-xl";
</script>

<section class="px-md py-5xl md:px-xl md:py-28">
	<SectionHeader title="Hackable all the way down." subtitle="Extend it as you see fit.">
		{#snippet stickers()}
			<Sticker tone="deep" rotate={-4}>Think</Sticker>
			<Sticker tone="soft" rotate={5} class="z-10 -mx-1.5 -translate-y-3">outside</Sticker>
			<Sticker tone="accent" rotate={-2}>the box</Sticker>
		{/snippet}
	</SectionHeader>

	<div class="mx-auto grid max-w-page grid-cols-1 gap-xl md:grid-cols-2">
		<div
			class="flex flex-col gap-xl md:order-first [&_a]:whitespace-nowrap [&_a]:text-foreground-default [&_a]:underline [&_a]:decoration-border-strong [&_a]:underline-offset-4 [&_a:hover]:decoration-foreground-default"
		>
			<Card rounded={false} padding="none" class={CARD}>
				<Corners />
				<h3 class={TITLE}>Infinitely extensible</h3>
				<p>
					You can implement your own repository storage backends or CI services by
					following the Tangled lexicon specification.
				</p>
				<p>
					Store your code anywhere, connect your CI to any provider, bring your own
					clients!
				</p>
			</Card>

			<Card rounded={false} padding="none" class={CARD}>
				<Corners />
				<h3 class={TITLE}>Completely open source</h3>
				<p>
					All of Tangled is open source and built with the community! Check out the
					<a href={MONOREPO}>monorepo</a> and join in on the fun.
				</p>
				<p>
					We welcome contributions however big or small. You can start contributing by
					picking up a <a href="{MONOREPO}/issues?label=good-first-issue"
						>good-first-issue</a
					>.
				</p>
			</Card>

			<Card rounded={false} padding="none" class={CARD}>
				<Corners />
				<h3 class={TITLE}>Built on AT Protocol</h3>
				<p>
					AT Protocol enables federated code collaboration. Submit pull requests or bug
					reports to any repository hosted on any server.
				</p>
				<p>
					<a href="https://docs.tangled.org" class="inline-flex items-center gap-2xs">
						Read the docs
						<ArrowRight class="size-4" aria-hidden="true" />
					</a>
				</p>
			</Card>
		</div>

		<DollyEditor class="order-first" />
	</div>
</section>
