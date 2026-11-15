<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import CircleDot from "$icon/circle-dot";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import ShieldCheck from "$icon/shield-check";
	import Reveal from "./Reveal.svelte";

	/*
	 * A repo's issues and pull requests, no words: the list's cards, each a title, its
	 * state pill, the author and a comment count, and a shield for the attestation in the
	 * author's own PDS. The cards rise in; then the middle pull request is merged, its pill
	 * turning from open to merged.
	 */
	const tickets = [
		{ title: "w-40", kind: "issue", merges: false },
		{ title: "w-52", kind: "pull", merges: true },
		{ title: "w-32", kind: "pull", merges: false }
	];
</script>

<Reveal items=".card" class="tickets">
	{#each tickets as ticket, i (i)}
		<div class="card">
			<span class={["bar strong", ticket.title]}></span>
			<span class="meta">
				<span class={["pill", ticket.merges && "merges"]}>
					<span class="glyphs">
						<span class="open">
							{#if ticket.kind === "issue"}<CircleDot />{:else}<GitPullRequest />{/if}
						</span>
						{#if ticket.merges}<span class="merged"><GitMerge /></span>{/if}
					</span>
					<span class="bar pill-bar"></span>
				</span>
				<span class="av"></span>
				<span class="bar w-12"></span>
				<span class="bar w-8 dim"></span>
				<span class="shield" title="attested"><ShieldCheck /></span>
			</span>
		</div>
	{/each}
</Reveal>

<style>
	:global(.tickets) {
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
	}
	.card {
		display: flex;
		flex-direction: column;
		gap: 0.75rem;
		padding: 0.875rem 1rem;
		border-radius: var(--radius-md, 0.375rem);
		background: var(--color-background-default);
		box-shadow: 0 0 0 1px var(--color-border-default);
	}
	.meta {
		display: flex;
		align-items: center;
		gap: 0.625rem;
	}
	.bar {
		display: block;
		height: 0.5rem;
		border-radius: 999px;
		background: color-mix(in srgb, var(--color-foreground-default) 22%, transparent);
	}
	.bar.strong {
		height: 0.625rem;
		background: color-mix(in srgb, var(--color-foreground-default) 28%, transparent);
	}
	.bar.dim {
		background: color-mix(in srgb, var(--color-foreground-default) 12%, transparent);
	}
	.av {
		width: 1.125rem;
		height: 1.125rem;
		border-radius: 50%;
		background: var(--color-background-inset);
		box-shadow: inset 0 0 0 1px var(--color-border-default);
	}

	/* the state pill, as TicketStatePill colours it: open green, merged in the accent */
	.pill {
		position: relative;
		display: inline-flex;
		align-items: center;
		gap: 0.375rem;
		padding: 0.25rem 0.5rem;
		border-radius: var(--radius-md, 0.375rem);
		background: var(--color-background-success-emphasis);
		color: var(--color-foreground-on-emphasis, #fff);
	}
	.pill :global(svg) {
		display: block;
		width: 0.875rem;
		height: 0.875rem;
	}
	.pill-bar {
		width: 1.75rem;
		height: 0.375rem;
		background: color-mix(in srgb, currentColor 75%, transparent);
	}
	/* the open and merged glyphs share one cell, so the swap is a crossfade */
	.glyphs {
		display: grid;
	}
	.glyphs > span {
		grid-area: 1 / 1;
	}
	.pill.merges {
		background: var(--color-background-info-emphasis);
	}
	.pill.merges .open {
		opacity: 0;
	}

	/* armed, the merging pull starts open; once the cards are in, it merges */
	:global(.reveal.armed) .pill.merges {
		background: var(--color-background-success-emphasis);
	}
	:global(.reveal.armed) .pill.merges .open {
		opacity: 1;
	}
	:global(.reveal.armed) .pill.merges .merged {
		opacity: 0;
	}
	:global(.reveal.playing) .pill.merges {
		animation: merge-bg 0.35s ease-out 1s both;
	}
	:global(.reveal.playing) .pill.merges .open {
		animation: fade-out 0.2s ease-out 1s both;
	}
	:global(.reveal.playing) .pill.merges .merged {
		animation: pop-in 0.35s ease-out 1.1s both;
	}
	@keyframes merge-bg {
		from {
			background: var(--color-background-success-emphasis);
		}
		to {
			background: var(--color-background-info-emphasis);
		}
	}
	@keyframes fade-out {
		from {
			opacity: 1;
		}
		to {
			opacity: 0;
		}
	}
	@keyframes pop-in {
		from {
			opacity: 0;
			scale: 0.6;
		}
		to {
			opacity: 1;
			scale: 1;
		}
	}

	.shield {
		display: grid;
		margin-left: auto;
		color: var(--color-background-info-emphasis);
	}
	.shield :global(svg) {
		width: 1rem;
		height: 1rem;
	}
</style>
