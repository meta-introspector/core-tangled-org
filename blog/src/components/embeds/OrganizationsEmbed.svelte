<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import Building from "$icon/building-2";
	import Settings from "$icon/settings";
	import Reveal from "./Reveal.svelte";

	/*
	 * Organizations, no words: the settings list's rows, each an organization with its
	 * handle, your role, its members' faces and a settings button. The rows rise in; then
	 * a new member's face joins the first organization.
	 */
	const organizations = [
		{ handle: "w-24", role: "w-10", members: 3, joins: true },
		{ handle: "w-32", role: "w-14", members: 2, joins: false }
	];
</script>

<Reveal items=".row" class="orgs">
	{#each organizations as organization, i (i)}
		<div class="row">
			<span class="mark"><Building /></span>
			<span class="lines">
				<span class={["bar strong", organization.handle]}></span>
				<span class={["bar dim", organization.role]}></span>
			</span>
			<span class="faces">
				{#each { length: organization.members } as _, m (m)}
					<span class="av"></span>
				{/each}
				{#if organization.joins}<span class="av new"></span>{/if}
			</span>
			<span class="button"><Settings /><span class="bar w-10"></span></span>
		</div>
	{/each}
</Reveal>

<style>
	/* the settings list: one bordered plate, rows split by hairlines */
	:global(.orgs) {
		display: flex;
		flex-direction: column;
		padding: 0 1rem;
		border-radius: var(--radius-md, 0.375rem);
		background: var(--color-background-default);
		box-shadow: 0 0 0 1px var(--color-border-default);
	}
	.row {
		display: flex;
		align-items: center;
		gap: 0.75rem;
		padding: 0.875rem 0;
	}
	.row + .row {
		border-top: 1px solid var(--color-border-default);
	}
	.mark {
		display: grid;
		color: var(--color-foreground-muted);
	}
	.mark :global(svg) {
		width: 1.125rem;
		height: 1.125rem;
	}
	.lines {
		display: flex;
		flex: 1;
		flex-direction: column;
		gap: 0.4375rem;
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
	.faces {
		display: flex;
	}
	.av {
		width: 1.25rem;
		height: 1.25rem;
		border-radius: 50%;
		background: var(--color-background-inset);
		box-shadow:
			0 0 0 2px var(--color-background-default),
			inset 0 0 0 1px var(--color-border-default);
	}
	.av + .av {
		margin-left: -0.375rem;
	}
	.av.new {
		background: color-mix(in srgb, var(--color-background-info-emphasis) 30%, var(--color-background-inset));
	}
	.button {
		display: flex;
		align-items: center;
		gap: 0.375rem;
		padding: 0.375rem 0.625rem;
		border-radius: var(--radius-md, 0.375rem);
		color: var(--color-foreground-muted);
	}
	.button :global(svg) {
		width: 0.875rem;
		height: 0.875rem;
	}

	/* armed, the new face waits; once the rows are in it slides into the stack */
	:global(.reveal.armed) .av.new {
		opacity: 0;
	}
	:global(.reveal.playing) .av.new {
		animation: join 0.45s cubic-bezier(0.2, 0.8, 0.2, 1) 0.8s both;
	}
	@keyframes join {
		from {
			opacity: 0;
			translate: 0.5rem 0;
			scale: 0.6;
		}
		to {
			opacity: 1;
			translate: 0 0;
			scale: 1;
		}
	}
</style>
