<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import "#lib/components/landing/landing.css";
	import "#lib/components/landing/material.css";
	import "#lib/components/landing/iso-stack.css";
	import "#lib/components/landing/features/features.css";
	import "#lib/components/landing/features/ci.css";
	import "#lib/components/landing/features/globe.css";
	import "#lib/components/landing/features/pr.css";
	import "#lib/components/landing/features/vouch.css";
	import "#lib/components/landing/hackable/hackable.css";
	import "#lib/components/landing/selfhost/selfhost.css";
	import "#lib/components/landing/updates/updates.css";
	import { onMount, type Snippet } from "svelte";
	import EmbossFilter from "#lib/components/landing/EmbossFilter.svelte";
	import { Guest, setGuest } from "#lib/components/landing/guest.svelte.ts";
	import { setThread, Thread } from "#lib/components/landing/thread/thread.svelte.ts";

	/*
	 * Story-only frame for the landing's pieces: the `.landing` scope its tokens and type live
	 * under, every section's stylesheet, the emboss filter the headings use, and the thread and
	 * guest contexts the sections and visuals read. Landing.svelte sets all of this up for the
	 * real page; a piece rendered alone needs it from here.
	 */

	interface Props {
		/** Pad the frame and centre its content (off for full-width sections and the page). */
		pad?: boolean;
		/** Cap the content's width (px), e.g. a card at its column width. */
		width?: number;
		/** Centre the content horizontally, at its own width (the visuals). */
		center?: boolean;
		children: Snippet;
	}

	let { pad = true, width, center = false, children }: Props = $props();

	setThread(new Thread());
	const guest = setGuest(new Guest());

	onMount(() => () => guest.destroy());
</script>

<div class="landing" class:frame-pad={pad}>
	<EmbossFilter />
	<div
		class="frame-content"
		class:frame-center={center}
		style:max-width={width ? `${width}px` : undefined}
	>
		{@render children()}
	</div>
</div>

<style>
	.frame-pad {
		display: grid;
		place-items: center;
		min-height: auto;
		padding: 120px 24px;
	}
	.frame-pad .frame-content {
		width: 100%;
	}
	.frame-center {
		display: grid;
		justify-items: center;
	}
</style>
