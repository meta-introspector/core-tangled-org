<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { onMount } from "svelte";
	import Lightbox from "#lib/components/ui/Lightbox.svelte";
	import { lightbox, zoomMarkupImages, type LightboxImage } from "#lib/lightbox.svelte.ts";

	const { Story } = defineMeta({
		title: "UI/Lightbox",
		component: Lightbox,
		tags: ["autodocs"]
	});

	const plate = (label: string, from: string, to: string, w = 1200, h = 800): string =>
		`data:image/svg+xml,${encodeURIComponent(
			`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${from}"/><stop offset="1" stop-color="${to}"/></linearGradient></defs><rect width="${w}" height="${h}" fill="url(#g)"/><text x="50%" y="50%" font-family="ui-sans-serif,system-ui" font-size="${Math.round(h / 8)}" fill="white" text-anchor="middle" dominant-baseline="middle">${label}</text></svg>`
		)}`;

	const shots: LightboxImage[] = [
		{
			src: plate("one", "#4568FF", "#93B0FF"),
			alt: "Screenshot one",
			width: 1200,
			height: 800
		},
		{
			src: plate("two", "#16a34a", "#bbf7d0"),
			alt: "Screenshot two",
			width: 1200,
			height: 800
		},
		{
			src: plate("three", "#dc2626", "#fca5a5", 900, 1200),
			alt: "Screenshot three, portrait",
			width: 900,
			height: 1200
		}
	];
</script>

<script lang="ts">
	let single = $state(true);
	let gallery = $state(true);
	let index = $state(0);

	onMount(zoomMarkupImages);
</script>

<Story name="Single image" asChild>
	<Lightbox open={single} images={[shots[0]]} onClose={() => (single = false)} />
</Story>

<Story name="Gallery" asChild>
	<Lightbox open={gallery} images={shots} bind:index onClose={() => (gallery = false)} />
</Story>

<Story name="From markup" asChild>
	<div class="markup flex flex-wrap gap-4 p-6">
		{#each shots as shot (shot.src)}
			<img
				src={shot.src}
				alt={shot.alt}
				class="h-32 w-auto rounded-md border border-border-default"
			/>
		{/each}
		<a href="https://tangled.org">
			<img
				src={plate("linked", "#f59e0b", "#fef08a")}
				alt="Screenshot inside a link"
				class="h-32 w-auto rounded-md border border-border-default"
			/>
		</a>
	</div>
	<Lightbox
		open={lightbox.open}
		images={lightbox.images}
		bind:index={lightbox.index}
		onClose={() => lightbox.close()}
	/>
</Story>
