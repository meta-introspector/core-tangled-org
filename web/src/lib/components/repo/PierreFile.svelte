<script lang="ts">
	import { untrack } from "svelte";
	import { File, type FileOptions } from "@pierre/diffs";
	import { clearPierreRender, pierreFileOptions } from "./pierre";

	interface Props {
		// the name shows in the header, and it helps find the highlighting language
		name: string;
		contents: string;
		// pierre's native overflow: wrap keeps the syntax highlighting, but it does not scroll
		wrap?: boolean;
		// this holds the server-prerendered shadow dom, and only the initial ssr render sets it
		prerenderedHTML?: string;
		// pierre receives this callback, and it fires after each async-safe render pass
		onPostRender?: FileOptions<undefined>["onPostRender"];
	}

	let { name, contents, wrap = false, prerenderedHTML, onPostRender }: Props = $props();

	let element: HTMLElement | undefined = $state();

	let instance: File | undefined;

	// this effect owns the instance, the same way PierreDiff does its manual updates.
	// a change in contents re-renders it in place, and does not replace the shadow dom
	$effect(() => {
		const host = element;
		if (!host) return;
		// scroll and wrap produce different enough layouts in the grid to need a
		// re-hydrate on toggle, and the toggle is rare
		const options: FileOptions<undefined> = {
			...pierreFileOptions(wrap),
			onPostRender
		};

		// sveltekit runs the load function again on hydration, so this prop never
		// reaches the client. pierre marks its ssr output with data-dehydrated. a
		// wrap toggle runs this effect again with the previous render still
		// present, so this code removes it, but keeps pierre's style nodes
		const dehydrated = host.shadowRoot?.querySelector("[data-dehydrated]") != null;
		if (prerenderedHTML === undefined && !dehydrated) clearPierreRender(host);
		const created = new File(options, undefined, true);
		// untracked here, because the render effect below owns updates
		created.hydrate({
			file: untrack(() => ({ name, contents })),
			fileContainer: host,
			prerenderedHTML
		});
		instance = created;

		return () => {
			created.cleanUp();
			instance = undefined;
		};
	});

	// hydrate paints the initial file. this effect covers later changes to
	// name and contents
	let firstRender = true;
	$effect(() => {
		const file = { name, contents };
		if (firstRender) {
			firstRender = false;
			return;
		}
		instance?.render({ file, forceRender: true });
	});
</script>

<diffs-container bind:this={element} class="diffs-container">
	{#if prerenderedHTML}
		<!-- this is pierre's own renderer output, and its hast builder escapes the token text -->
		<!-- eslint-disable-next-line svelte/no-at-html-tags -->
		<template shadowrootmode="open">{@html prerenderedHTML}</template>
	{/if}
</diffs-container>
