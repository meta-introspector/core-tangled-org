<script lang="ts">
	import { untrack } from "svelte";
	import { FileDiff, type FileDiffMetadata, type FileDiffOptions } from "@pierre/diffs";
	import {
		clearPierreRender,
		pierreDiffOptions,
		type DiffStyle
	} from "$lib/components/repo/pierre";
	import BlameOverlay from "$lib/components/repo/blame/BlameOverlay.svelte";
	import { BlameHover } from "$lib/components/repo/blame/hover.svelte";
	import type { Blame } from "$lib/components/repo/blame/types";

	interface Props {
		files: FileDiffMetadata[];
		// side-by-side vs stacked
		diffStyle?: DiffStyle;
		// server-prerendered shadow dom, aligned with files. only set for the
		// initial ssr, client navigations let pierre paint on its own
		prerenderedHTML?: (string | undefined)[];
		// one run per stretch of lines sharing a commit, absent when blame is off
		blame?: Blame;
	}

	let { files, diffStyle = "unified", prerenderedHTML = [], blame }: Props = $props();

	let container: HTMLElement | undefined = $state();
	let wrapper: HTMLElement | undefined = $state();

	const hover = new BlameHover(() => wrapper);

	// an added line exists in no commit yet, only context and deletions carry
	// history worth blaming
	const options = (style: DiffStyle): FileDiffOptions<undefined> => ({
		...pierreDiffOptions(style),
		onLineEnter: ({ lineNumber, lineElement, lineType, event }) => {
			if (!blame || event.pointerType === "touch") return;
			if (lineType === "change-addition") return hover.hide();
			hover.enter(lineNumber, lineElement);
		},
		onLineLeave: () => hover.leave()
	});

	$effect(() => {
		if (!blame) hover.hide();
	});

	let mounted: { instance: FileDiff; file: FileDiffMetadata }[] = [];
	// the style at hydrate time, the options effect skips right after a
	// (re)mount
	let mountedStyle: DiffStyle | undefined;

	// pierre does not update on its own. hydrate paints once per file, prop
	// changes re-render. diffStyle is read untracked so a toggle re-renders
	// through the effect below, a remount would lose expanded hunks
	const mountAll = (source: FileDiffMetadata[], html: (string | undefined)[]) => {
		const host = container;
		if (!host) return;
		for (const { instance } of mounted) instance.cleanUp();
		mounted = [];

		mounted = source.map((file, index) => {
			const element = host.children[index] as HTMLElement;
			// the html prop never reaches the client, pierre marks its ssr
			// output with data-dehydrated. a style toggle lands here with the
			// previous style's render: drop it, keep pierre's own style nodes
			if (
				html[index] === undefined &&
				element.shadowRoot?.querySelector("[data-dehydrated]") == null
			)
				clearPierreRender(element);
			const instance = new FileDiff(options(untrack(() => diffStyle)), undefined, true);
			instance.hydrate({
				fileDiff: file,
				fileContainer: element,
				prerenderedHTML: html[index]
			});
			return { instance, file };
		});
		mountedStyle = untrack(() => diffStyle);
	};

	$effect(() => {
		mountAll(files, prerenderedHTML);
		return () => {
			for (const { instance } of mounted) instance.cleanUp();
			mounted = [];
		};
	});

	$effect(() => {
		const style = diffStyle;
		if (style === mountedStyle) return;
		mountedStyle = style;
		for (const { instance, file } of mounted) {
			instance.setOptions(options(style));
			instance.render({ fileDiff: file, forceRender: true });
		}
	});
</script>

<div bind:this={wrapper} class="relative">
	<div bind:this={container} class="flex flex-col gap-4">
		{#each files, index (index)}
			<diffs-container class="diffs-container">
				{#if prerenderedHTML[index]}
					<!-- eslint-disable-next-line svelte/no-at-html-tags -- pierre's own renderer output, token text is escaped by its hast builder -->
					<template shadowrootmode="open">{@html prerenderedHTML[index]}</template>
				{/if}
			</diffs-container>
		{/each}
	</div>
	{#if blame}
		<BlameOverlay {blame} {hover} />
	{/if}
</div>
