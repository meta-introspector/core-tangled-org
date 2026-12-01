<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import "#lib/components/landing/landing.css";
	import "#lib/components/landing/material.css";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import Check from "$icon/check";
	import Github from "$icon/github";
	import Gitlab from "$icon/gitlab";
	import Minus from "$icon/minus";
	import Mountain from "$icon/mountain";
	import EmbossFilter from "#lib/components/landing/EmbossFilter.svelte";
	import Footer from "#lib/components/landing/shell/Footer.svelte";
	import Navbar from "#lib/components/landing/shell/Navbar.svelte";
	import Container from "#lib/components/landing/ui/Container.svelte";
	import Heading from "#lib/components/landing/ui/Heading.svelte";
	import Section from "#lib/components/landing/ui/Section.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Logo from "#lib/components/ui/Logo.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import MoveArt from "#routes/compare/MoveArt.svelte";

	type Status = "yes" | "partial" | "no";
	type Cell = [Status, string];

	interface Forge {
		name: string;
		note: string;
		icon?: Component<SvelteHTMLElements["svg"]>;
	}

	interface Row {
		title: string;
		body: string;
		cells: [Cell, Cell, Cell, Cell];
	}

	const FORGES: Forge[] = [
		{ name: "Tangled", note: "Git forge on the AT Protocol" },
		{ name: "GitHub", note: "Hosted, proprietary", icon: Github },
		{ name: "GitLab", note: "Hosted or self-managed, open core", icon: Gitlab },
		{ name: "Forgejo", note: "Codeberg or self-hosted, open source", icon: Mountain }
	];

	const GROUPS: { title: string; rows: Row[] }[] = [
		{
			title: "Ownership",
			rows: [
				{
					title: "Data ownership and portability",
					body: "Where your repos, issues and pull requests live, and whether you can take them with you.",
					cells: [
						["yes", "Social data on your account; repo data on the knot"],
						["no", "Held by GitHub; export through the API"],
						["partial", "Project export and import between instances"],
						["partial", "Repository export; data held by the instance"]
					]
				},
				{
					title: "Identity and login",
					body: "Whether your account belongs to the platform or to you.",
					cells: [
						["yes", "AT Protocol identity; your own domain as a handle"],
						["no", "GitHub account"],
						["partial", "GitLab account; SSO on self-managed"],
						["no", "Separate account per instance"]
					]
				},
				{
					title: "Federation",
					body: "Whether people on different servers can collaborate",
					cells: [
						["yes", "Knots federate over AT Protocol"],
						["no", "Single platform"],
						["no", "Instances are separate"],
						["partial", "ActivityPub federation in progress"]
					]
				}
			]
		},
		{
			title: "Infrastructure",
			rows: [
				{
					title: "Self-hosting",
					body: "Running the service on hardware you control.",
					cells: [
						["yes", "Knots and spindles on your machines"],
						["partial", "Enterprise Server, paid"],
						["yes", "Self-managed CE and EE"],
						["yes", "Run your own Forgejo instance"]
					]
				},
				{
					title: "CI",
					body: "Built-in pipelines and where they can run.",
					cells: [
						["yes", "Spindles: Nix, microVMs, bring your own engine"],
						["yes", "GitHub Actions"],
						["yes", "GitLab CI/CD"],
						["yes", "Woodpecker or Forgejo Actions"]
					]
				},
				{
					title: "Open source",
					body: "Whether you can read, fork and run the code behind the platform.",
					cells: [
						["yes", "All the code, MIT"],
						["no", "Proprietary"],
						["partial", "Open core"],
						["yes", "Forgejo, GPL"]
					]
				}
			]
		},
		{
			title: "Collaboration",
			rows: [
				{
					title: "Stacked pull requests",
					body: "Reviewing a large change as a series of small dependent ones.",
					cells: [
						["yes", "Native, built on Jujutsu change IDs"],
						["partial", "Native, in public preview"],
						["yes", "Native since 19.1, plus glab CLI"],
						["no", "Not supported"]
					]
				},
				{
					title: "Social features",
					body: "Following people, a timeline, and signals about who you are working with.",
					cells: [
						["yes", "Follows, stars, timeline and vouching"],
						["yes", "Follows, stars, feed"],
						["partial", "Follows, stars, activity feed"],
						["partial", "Follows and stars"]
					]
				}
			]
		}
	];

	const STATUS_LABEL: Record<Status, string> = {
		yes: "Supported",
		partial: "Partly supported",
		no: "Not supported"
	};

	const DOCS = "https://tangled.org/docs";
</script>

<Meta
	title="Compare · Tangled"
	description="See how Tangled compares to GitHub, GitLab and Forgejo on ownership, federation, stacked PRs and CI."
	canonical="https://tangled.org/compare"
/>

{#snippet status(value: Status)}
	<span class="cmp-status cmp-{value}" title={STATUS_LABEL[value]}>
		{#if value === "yes"}
			<Check aria-hidden="true" />
		{:else if value === "no"}
			<Minus aria-hidden="true" />
		{:else}
			<span aria-hidden="true">~</span>
		{/if}
		<span class="sr-only">{STATUS_LABEL[value]}</span>
	</span>
{/snippet}

<div class="landing cmp">
	<div class="page-grid l" aria-hidden="true"></div>
	<div class="page-grid r" aria-hidden="true"></div>
	<EmbossFilter />
	<Navbar />
	<main>
		<Section class="cmp-hero-section">
			<Container class="cmp-hero">
				<Heading
					level={1}
					size="display"
					solid="See how we"
					dim="stack against the rest"
					stacked
				/>
				<p class="cmp-lead">
					Here's how Tangled compares to GitHub, GitLab and Forgejo on features.
				</p>
				<div class="cmp-actions">
					<Button variant="primary" size="large" href={resolve("/signup")}
						>Join now</Button
					>
					<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- in-page anchor -->
					<a href="#comparison" class="cmp-link-button">View the comparison</a>
				</div>
			</Container>
		</Section>

		<Section id="comparison" class="cmp-table-section">
			<Container>
				<div class="cmp-scroll">
					<table class="cmp-table">
						<thead>
							<tr>
								<td></td>
								{#each FORGES as forge, i (forge.name)}
									<th scope="col" class={[i === 0 && "cmp-ours"]}>
										<span class="cmp-forge">
											{#if forge.icon}
												{@const Icon = forge.icon}
												<Icon aria-hidden="true" />
											{:else}
												<Logo class="cmp-logo" />
											{/if}
											{forge.name}
										</span>
										<span class="cmp-note">{forge.note}</span>
									</th>
								{/each}
							</tr>
						</thead>
						{#each GROUPS as group (group.title)}
							<tbody>
								<tr class="cmp-group">
									<th scope="rowgroup">{group.title}</th>
									<td class="cmp-ours"></td>
									<td colspan="3"></td>
								</tr>
								{#each group.rows as row (row.title)}
									<tr class="cmp-row">
										<th scope="row">
											<span class="cmp-row-title">{row.title}</span>
											<span class="cmp-row-body">{row.body}</span>
										</th>
										{#each row.cells as [value, text], i (i)}
											<td class={[i === 0 && "cmp-ours"]}>
												{@render status(value)}
												<span class="cmp-cell">{text}</span>
											</td>
										{/each}
									</tr>
								{/each}
							</tbody>
						{/each}
					</table>
				</div>
				<p class="cmp-footnote">
					Features marked preview or experimental reflect their status in official
					documentation as of October 2026.
				</p>
			</Container>
		</Section>

		<Section class="cmp-move">
			<Container class="cmp-move-inner">
				<div class="cmp-move-copy">
					<Heading
						solid="Moving over from GitHub?"
						dim="It takes a few minutes."
						stacked
					/>
					<p class="cmp-lead">
						The importer copies your repositories, including private ones, and you keep
						working with the same Git remotes.
					</p>
					<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- external docs -->
					<a href="{DOCS}/migrating-from-github/" class="cmp-arrow-link">
						Read the migration guide
						<ArrowRight aria-hidden="true" />
					</a>
				</div>
				<MoveArt />
			</Container>
		</Section>
	</main>
	<Footer />
</div>

<style>
	.cmp {
		display: flex;
		flex-direction: column;
	}
	main {
		flex: 1;
		padding-top: var(--nav-h);
	}

	.cmp-lead {
		max-width: 440px;
		font-size: 1rem;
		font-weight: 450;
		line-height: 1.5;
		letter-spacing: -0.01em;
		color: var(--muted);
	}

	.cmp :global(.cmp-hero) {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 24px;
	}
	.cmp-actions {
		display: flex;
		flex-wrap: wrap;
		gap: 12px;
		margin-top: 16px;
	}
	.cmp-link-button {
		display: inline-flex;
		align-items: center;
		min-height: 2.25rem;
		padding-inline: 12px;
		border: 1px solid var(--line);
		border-radius: var(--radius-md);
		font-size: 1rem;
		color: var(--text);
		text-decoration: none;
		background: var(--color-background-default);

		&:hover {
			background: var(--color-background-inset);
		}
	}

	.cmp :global(.cmp-table-section) {
		padding-top: 0;
	}
	.cmp :global(.cmp-hero-section) {
		padding-block: var(--page-top) 80px;
	}
	.cmp :global(.cmp-hero > *),
	.cmp :global(.cmp-table-section) {
		animation: cmp-rise 600ms cubic-bezier(0.22, 1, 0.36, 1) both;
		animation-delay: calc(80ms + var(--i, 0) * 90ms);
	}
	.cmp :global(.cmp-hero > :nth-child(2)) {
		--i: 1;
	}
	.cmp :global(.cmp-hero > :nth-child(3)) {
		--i: 2;
	}
	.cmp :global(.cmp-table-section) {
		--i: 3;
	}
	@keyframes cmp-rise {
		from {
			opacity: 0.01;
			translate: 0 14px;
		}
	}
	.cmp-scroll {
		overflow-x: auto;
		margin-inline: calc(-1 * var(--gutter));
		padding-inline: var(--gutter);
	}
	.cmp-table {
		width: 100%;
		min-width: 900px;
		border-collapse: separate;
		border-spacing: 0;
		table-layout: fixed;
		font-size: 0.875rem;
		line-height: 1.4;

		th,
		td {
			padding: 16px 20px;
			text-align: left;
			vertical-align: top;
			font-weight: inherit;
		}
		thead th {
			padding-top: 20px;
			padding-bottom: 28px;
		}
		thead td,
		.cmp-group th,
		.cmp-row th {
			width: 26%;
		}
	}
	.cmp-ours {
		background: var(--color-background-inset);
		border-inline: 1px solid var(--hairline);
	}
	thead .cmp-ours {
		border-top: 1px solid var(--hairline);
		border-radius: 12px 12px 0 0;
	}
	tbody:last-of-type .cmp-row:last-child .cmp-ours {
		border-bottom: 1px solid var(--hairline);
		border-radius: 0 0 12px 12px;
	}

	.cmp-forge {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 1rem;
		font-weight: 500;
		color: var(--text);
		white-space: nowrap;

		:global(svg) {
			width: 16px;
			height: 16px;
		}
	}
	.cmp-note {
		display: block;
		margin-top: 6px;
		color: var(--muted);
	}

	.cmp-group th {
		padding-top: 32px;
		padding-bottom: 4px;
		font-size: 1rem;
		color: var(--muted);
	}
	.cmp-row + .cmp-row > * {
		border-top: 1px solid var(--hairline);
	}
	.cmp-row-title {
		display: block;
		font-size: 1rem;
		font-weight: 500;
		color: var(--text);
	}
	.cmp-row-body {
		display: block;
		margin-top: 6px;
		color: var(--muted);
	}
	.cmp-cell {
		display: block;
		margin-top: 10px;
		color: var(--muted);
	}
	.cmp-ours .cmp-cell {
		color: var(--text);
	}

	.cmp-status {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 18px;
		height: 18px;
		border-radius: 999px;
		font-size: 0.8125rem;
		font-weight: 700;
		line-height: 1;

		:global(svg) {
			width: 12px;
			height: 12px;
			stroke-width: 3;
		}
	}
	.cmp-yes {
		color: var(--color-foreground-success);
		background: color-mix(in oklch, var(--color-foreground-success) 18%, transparent);
	}
	.cmp-partial {
		color: var(--color-foreground-warning);
		background: color-mix(in oklch, var(--color-foreground-warning) 18%, transparent);
	}
	.cmp-no {
		color: var(--color-foreground-danger);
		background: color-mix(in oklch, var(--color-foreground-danger) 18%, transparent);
	}

	.cmp-footnote {
		margin-top: 24px;
		font-size: 0.8125rem;
		color: var(--text-3);
	}

	.cmp :global(.cmp-move-inner) {
		display: grid;
		align-items: center;
		justify-items: center;
		gap: 56px;

		@media (width >= 64rem) {
			grid-template-columns: 1fr 1fr;
			justify-items: stretch;
		}
	}
	.cmp-move-copy {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 24px;
		justify-self: stretch;
	}
	.cmp-arrow-link {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-weight: 500;
		color: var(--text);
		text-decoration: underline;
		text-decoration-color: var(--line);
		text-underline-offset: 4px;

		&:hover {
			text-decoration-color: var(--text);
		}
		:global(svg) {
			width: 16px;
			height: 16px;
		}
	}
</style>
