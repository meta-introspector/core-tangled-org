<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import "#lib/components/landing/landing.css";
	import "#lib/components/landing/material.css";
	import EmbossFilter from "#lib/components/landing/EmbossFilter.svelte";
	import Footer from "#lib/components/landing/shell/Footer.svelte";
	import Navbar from "#lib/components/landing/shell/Navbar.svelte";
	import Container from "#lib/components/landing/ui/Container.svelte";
	import Section from "#lib/components/landing/ui/Section.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import CompanyArt from "#routes/company/CompanyArt.svelte";
</script>

<Meta
	title="Company · Tangled"
	description="We're building the future of social coding: a radically open platform, on open protocols."
	canonical="https://tangled.org/company"
/>

<div class="landing co">
	<div class="page-grid l" aria-hidden="true"></div>
	<div class="page-grid r" aria-hidden="true"></div>
	<EmbossFilter />
	<Navbar />
	<main>
		<Section>
			<Container class="co-copy">
				<h1 class="l-heading l-heading-display co-heading co-rise">
					<span class="dim">We’re building the future of</span>
					<span class="solid">social coding</span>
				</h1>
				<div class="co-body co-rise" style:--delay="0.15s">
					<p class="l-body">
						Building excellent software needs people to work together, and we want to
						build the best possible infrastructure that enables developers to
						collaborate on code.
					</p>
					<p class="l-body">
						We believe the way to get there is by building a radically open platform, on
						open protocols; giving our users the flexibility to build and extend Tangled
						as they see fit.
					</p>
					<p class="l-body">
						The future of software engineering appears to be a moving target and our
						approach gives us maximum agility to move with it.
					</p>
					<p class="l-body">
						A core tenet of our engineering culture: the software we build has to
						outlast the company itself.
					</p>
					<p class="l-body">
						We're a globally remote team, headquartered in Helsinki, Finland. We hire
						intentionally, and prefer to find people through referrals and our own
						network.
					</p>
				</div>
			</Container>
		</Section>

		<Container class="co-art">
			<CompanyArt />
		</Container>
	</main>
	<Footer />
</div>

<style>
	.co {
		display: flex;
		flex-direction: column;
	}
	main {
		flex: 1;
		padding-top: var(--nav-h);
	}

	.co :global(.co-copy) {
		display: grid;
		gap: 40px;

		@media (width >= 64rem) {
			grid-template-columns: 1fr 1fr;
			gap: 80px;
		}
	}

	.co :global(.co-heading) {
		text-wrap: balance;
	}

	.co-body {
		display: flex;
		flex-direction: column;
		gap: 1.4em;

		.l-body {
			font-size: 1.0625rem;

			@media (width >= 64rem) {
				font-size: 1.1875rem;
			}
		}

		@media (width >= 64rem) {
			padding-top: 0.5rem;
		}
	}

	.co :global(.co-art) {
		max-width: 1000px;
		margin-bottom: var(--section-y);
	}

	.co :global(.co-rise) {
		animation: co-rise 0.7s var(--ease-out) var(--delay, 0s) both;
	}

	@keyframes co-rise {
		from {
			opacity: 0;
			translate: 0 10px;
		}
	}
</style>
