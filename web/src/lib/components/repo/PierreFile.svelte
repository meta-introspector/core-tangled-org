<script lang="ts">
	import { untrack } from "svelte";
	import { File, type FileOptions } from "@pierre/diffs";
	import { browser } from "$app/env";
	import {
		clearPierreRender,
		pierreFileOptions,
		prerenderFile
	} from "#lib/components/repo/pierre.ts";
	import BlameOverlay from "#lib/components/repo/blame/BlameOverlay.svelte";
	import { BlameHover } from "#lib/components/repo/blame/hover.svelte.ts";
	import type { Blame } from "#lib/components/repo/blame/types.ts";

	interface Props {
		// used for the header and to infer the highlighting language
		name: string;
		contents: string;
		// pierre's native overflow: wrap keeps highlighting instead of scrolling
		wrap?: boolean;
		// forwarded to pierre, fires after every (async-safe) render pass
		onPostRender?: FileOptions<undefined, undefined>["onPostRender"];
		// one run per stretch of lines sharing a commit, absent when blame is off
		blame?: Blame;
	}

	let { name, contents, wrap = false, onPostRender, blame }: Props = $props();

	let element: HTMLElement | undefined = $state();
	let wrapper: HTMLElement | undefined = $state();

	const hover = new BlameHover(() => wrapper);

	const options = (forWrap: boolean): FileOptions<undefined, undefined> => ({
		...pierreFileOptions(forWrap),
		onPostRender,
		onLineEnter: ({ lineNumber, lineElement, event }) => {
			if (!blame || event.pointerType === "touch") return;
			hover.enter(lineNumber, lineElement);
		},
		onLineLeave: () => hover.leave()
	});

	$effect(() => {
		if (!blame) hover.hide();
	});

	let instance: File | undefined;

	// same manual updates as PierreDiff, this effect owns the instance,
	// a contents swap re-renders in place instead of a shadow dom teardown
	$effect(() => {
		const host = element;
		if (!host) return;
		// scroll and wrap lay out differently enough in grid to re-hydrate on
		// toggle, and the toggle is rare
		const dehydrated = host.shadowRoot?.querySelector("[data-dehydrated]") != null;
		if (!dehydrated) clearPierreRender(host);
		// pierre hands its re-renders (a finished highlight) to the owner
		const created: File = new File(options(wrap), undefined, () =>
			created.render({ file: untrack(() => ({ name, contents })), forceRender: true })
		);
		// untracked, the render effect below owns updates
		created.hydrate({
			file: untrack(() => ({ name, contents })),
			fileContainer: host
		});
		instance = created;

		return () => {
			created.cleanUp();
			instance = undefined;
		};
	});

	// hydrate paints the initial file, this pass covers later name/contents
	// changes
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

<div bind:this={wrapper} class="relative">
	<diffs-container
		data-testid="fileContents"
		data-filename={name}
		bind:this={element}
		class="diffs-container"
	>
		{#if !browser}
			{@const prerenderedHTML = await prerenderFile(name, contents)}
			{#if prerenderedHTML}
				<!-- eslint-disable-next-line svelte/no-at-html-tags -- pierre's own renderer output, token text is escaped by its hast builder -->
				<template shadowrootmode="open">{@html prerenderedHTML}</template>
			{/if}
		{/if}
	</diffs-container>
	{#if blame}
		<BlameOverlay {blame} {hover} />
	{/if}
</div>
