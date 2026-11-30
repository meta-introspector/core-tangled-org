<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	import type { Snippet } from "svelte";

	export interface LegalSection {
		id: string;
		title: string;
		body: Snippet;
	}
</script>

<script lang="ts">
	import "#lib/components/landing/landing.css";
	import "#lib/components/landing/material.css";
	import { onMount } from "svelte";
	import { SvelteSet } from "svelte/reactivity";
	import OctagonAlert from "$icon/octagon-alert";
	import EmbossFilter from "#lib/components/landing/EmbossFilter.svelte";
	import Footer from "#lib/components/landing/shell/Footer.svelte";
	import Navbar from "#lib/components/landing/shell/Navbar.svelte";
	import Container from "#lib/components/landing/ui/Container.svelte";

	/*
	 * A legal document in the landing's shell: the title, a contents list on the thread that
	 * follows the section on screen, then the numbered sections and a closing note.
	 */
	interface Props {
		title: string;
		subtitle: string;
		/** Shown as written, e.g. "October 23, 2026". */
		updated: string;
		intro: Snippet;
		sections: LegalSection[];
		note?: Snippet;
	}

	let { title, subtitle, updated, intro, sections, note }: Props = $props();

	let current = $state("");

	onMount(() => {
		current = sections[0]?.id ?? "";
		const visible = new SvelteSet<string>();
		const observer = new IntersectionObserver(
			(entries) => {
				for (const entry of entries) {
					if (entry.isIntersecting) visible.add(entry.target.id);
					else visible.delete(entry.target.id);
				}
				const first = sections.find((section) => visible.has(section.id));
				if (first) current = first.id;
			},
			{ rootMargin: "-20% 0px -60% 0px" }
		);
		for (const section of sections) {
			const element = document.getElementById(section.id);
			if (element) observer.observe(element);
		}
		return () => observer.disconnect();
	});
</script>

<div class="landing lg">
	<div class="page-grid l" aria-hidden="true"></div>
	<div class="page-grid r" aria-hidden="true"></div>
	<EmbossFilter />
	<Navbar />
	<main>
		<Container class="lg-grid">
			<header class="lg-head">
				<h1 class="l-heading l-heading-section">
					<span class="solid">{title}</span>
				</h1>
				<p class="lg-subtitle">{subtitle}</p>
			</header>
			<nav class="lg-toc" aria-label="Contents">
				<ol>
					{#each sections as section (section.id)}
						<li>
							<a
								href="#{section.id}"
								aria-current={current === section.id ? "location" : undefined}
								>{section.title}</a
							>
						</li>
					{/each}
				</ol>
			</nav>

			<article class="lg-doc">
				<p class="lg-updated">Last updated: {updated}</p>
				<div class="lg-intro">{@render intro()}</div>

				{#each sections as section, i (section.id)}
					<section id={section.id}>
						<h2><span class="lg-num">{i + 1}.</span>{section.title}</h2>
						<div class="lg-body">{@render section.body()}</div>
					</section>
				{/each}

				{#if note}
					<aside class="lg-note">
						<OctagonAlert aria-hidden="true" />
						<div>{@render note()}</div>
					</aside>
				{/if}
			</article>
		</Container>
	</main>
	<Footer />
</div>

<style>
	.lg {
		display: flex;
		flex-direction: column;
	}
	main {
		flex: 1;
		padding-top: var(--nav-h);
		padding-bottom: var(--section-y);
	}

	.lg-head {
		display: flex;
		flex-direction: column;
		gap: 16px;
		padding-block: var(--page-top) 16px;

		@media (width >= 64rem) {
			grid-column: 2;
			padding-bottom: 32px;
		}
	}
	.lg-subtitle {
		font-size: 1rem;
		color: var(--muted);
	}

	.lg :global(.lg-grid) {
		display: grid;
		gap: 0 48px;
		animation: lg-rise 0.7s var(--ease-out) both;

		@media (width >= 64rem) {
			grid-template-columns: 220px minmax(0, 640px);
			column-gap: 96px;
		}
	}

	.lg-toc {
		display: none;

		@media (width >= 64rem) {
			display: block;
			position: sticky;
			top: calc(var(--nav-h) + 32px);
			grid-column: 1;
			grid-row: 2;
			align-self: start;
		}

		ol {
			position: relative;
			display: flex;
			flex-direction: column;
			gap: 10px;
			margin: 0;
			padding: 2px 0 2px 20px;
			list-style: none;
			border-left: 1.5px solid var(--thread);
		}
		li {
			position: relative;
		}
		li::before {
			content: "";
			position: absolute;
			top: 50%;
			left: -20px;
			width: 7px;
			height: 7px;
			border: 1.5px solid var(--thread);
			border-radius: 50%;
			background: var(--bg);
			translate: calc(-50% - 0.75px) -50%;
		}
		a {
			display: block;
			font-size: 0.8125rem;
			line-height: 1.4;
			color: var(--muted);
			text-decoration: none;
			transition: color 0.15s;

			&:hover {
				color: var(--text);
			}
			&[aria-current] {
				color: var(--text);
			}
		}
		li:has(a[aria-current])::before {
			background: var(--thread);
		}
	}

	.lg-doc {
		font-size: 0.9375rem;
		line-height: 1.6;
		color: var(--muted);

		section {
			scroll-margin-top: calc(var(--nav-h) + 24px);
			margin-top: 40px;
		}
		h2 {
			display: flex;
			gap: 10px;
			margin: 0 0 12px;
			font-family: var(--font-display);
			font-size: 1.25rem;
			font-weight: 450;
			line-height: 1.3;
			color: var(--text);
		}
		.lg-num {
			min-width: 1.5ch;
			font-variant-numeric: tabular-nums;
		}
	}
	.lg-updated {
		margin-bottom: 20px;
		font-size: 0.8125rem;
		color: var(--text-3);
	}
	.lg-intro :global(p) {
		color: var(--text);
	}

	.lg-body,
	.lg-intro {
		display: flex;
		flex-direction: column;
		gap: 12px;

		:global(ul) {
			display: flex;
			flex-direction: column;
			gap: 4px;
			margin: 0;
			padding-left: 1.25em;
			list-style: disc;
		}
		:global(li::marker) {
			color: var(--text-3);
		}
		:global(h3) {
			margin-top: 8px;
			font-size: 0.9375rem;
			font-weight: 500;
			color: var(--text);
		}
		:global(strong) {
			font-weight: 500;
			color: var(--text);
		}
		:global(a) {
			color: var(--text);
			text-decoration: underline;
			text-decoration-color: var(--line);
			text-underline-offset: 3px;

			&:hover {
				text-decoration-color: var(--text);
			}
		}
		:global(table) {
			width: 100%;
			border-collapse: collapse;
			font-size: 0.875rem;
		}
		:global(th) {
			padding: 8px 12px 8px 0;
			text-align: left;
			font-weight: 500;
			color: var(--text);
			border-bottom: 1px solid var(--line);
		}
		:global(td) {
			padding: 10px 12px 10px 0;
			vertical-align: top;
			border-bottom: 1px solid var(--hairline);
		}
	}

	.lg-note {
		display: flex;
		gap: 10px;
		margin-top: 48px;
		font-size: 0.875rem;
		color: var(--muted);

		:global(svg) {
			flex-shrink: 0;
			width: 15px;
			height: 15px;
			margin-top: 3px;
			color: var(--text-3);
		}
	}

	@keyframes lg-rise {
		from {
			opacity: 0;
			translate: 0 10px;
		}
	}
</style>
