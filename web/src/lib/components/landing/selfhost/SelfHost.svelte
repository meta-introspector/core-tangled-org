<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import "#lib/components/landing/selfhost/selfhost.css";
	import type { Component } from "svelte";
	import { onMount } from "svelte";
	import { getGuest } from "#lib/components/landing/guest.svelte.ts";
	import { Chain, Live } from "#lib/components/landing/live.svelte.ts";
	import { play } from "#lib/components/landing/sound.ts";
	import { getThread } from "#lib/components/landing/thread/thread.svelte.ts";
	import Container from "#lib/components/landing/ui/Container.svelte";
	import Heading from "#lib/components/landing/ui/Heading.svelte";
	import Section from "#lib/components/landing/ui/Section.svelte";

	/*
	 * Bring your own box: centred heading, then three numbered steps on the copy column and
	 * one machine on the right, picked at random and drawn in isometric (electronics/). The
	 * machine's indigo part is the toy: idle, it bobs; clicked, it goes home (click again to
	 * pull it back out): a cartridge into a console, a floppy into a computer, a cartridge onto
	 * a Raspberry Pi's pins.
	 */

	const guest = getGuest();
	const thread = getThread();

	type Machine = Component<{ ontoggle?: (inserted: boolean) => void }>;

	const STEPS = [step1, step2, step3];
	const MACHINES: { name: string; load: () => Promise<{ default: Machine }> }[] = [
		{
			name: "a knot",
			load: () => import("#lib/components/landing/selfhost/electronics/SnesCartridge.svelte")
		},
		{
			name: "the NixOS module",
			load: () => import("#lib/components/landing/selfhost/electronics/FloppyComputer.svelte")
		},
		{
			name: "a VPS",
			load: () => import("#lib/components/landing/selfhost/electronics/PiCartridge.svelte")
		}
	];

	/** Picked at random and fetched after mount, so nothing shows until then. */
	let index = $state<number>();
	let machine = $state<{ name: string; device: Machine }>();

	const live = new Live(0.4);

	function toggled(down: boolean) {
		if (!down || !machine || guest.done.has("byo")) return;
		guest.markDone("byo");
		guest.ev("byo", "you", "is self-hosting " + machine.name, {
			sub: "joined the Federation of Forges"
		});
		guest.ev(
			"byo",
			"pixel",
			"waved at your homelab",
			{ q: "welcome to the federation 👋" },
			1600
		);
	}

	async function show(i: number) {
		index = i;
		const { name, load } = MACHINES[i];
		const { default: device } = await load();
		if (index === i) machine = { name, device };
	}

	let hopping = $state(false);
	const hops = new Chain(() => live.running);
	function hop() {
		hopping = true;
		hops.wait(3000, hop);
	}

	function measure(word: HTMLElement) {
		const letters = [...word.querySelectorAll<HTMLElement>(".sh-letter")];
		const observer = new ResizeObserver(() => {
			word.style.setProperty("--w", `${word.offsetWidth}px`);
			for (const letter of letters) letter.style.setProperty("--x", `${letter.offsetLeft}px`);
		});
		observer.observe(word);
		return () => observer.disconnect();
	}

	function landed(event: AnimationEvent & { currentTarget: HTMLElement }) {
		if (
			event.animationName === "sh-hop" &&
			event.target === event.currentTarget.lastElementChild
		)
			hopping = false;
	}

	function cycle() {
		if (index === undefined) return;
		play("toggle", { theme: "mech" });
		void show((index + 1) % MACHINES.length);
	}

	onMount(() => {
		void show(Math.floor(Math.random() * MACHINES.length));
		hops.wait(3000, hop);
	});
</script>

<Section class="sh" id="self-host">
	<Container width="rail">
		<div data-held={!live.running || undefined} {@attach live.watch}>
			<header class="sh-head">
				<Heading
					class="gh"
					solid="Self-host any part of Tangled."
					dim={homelab}
					{@attach thread.knot({ id: "self-host", label: "Self-host" })}
				/>
			</header>

			<div class="sh-body">
				<ol class="sh-steps">
					{#each STEPS as text, i (i)}
						<li class="sh-step">
							<span class="sh-n" aria-hidden="true"><span>{i + 1}</span></span>
							<p class="sh-t">{@render text()}</p>
						</li>
					{/each}
				</ol>

				<div class="sh-stage">
					{#key machine}
						{#if machine}
							<div class="sh-vis">
								<machine.device ontoggle={toggled} />
							</div>
						{/if}
					{/key}
				</div>
			</div>
		</div>
	</Container>
</Section>

{#snippet homelab()}
	On the cloud or in your <button
		type="button"
		class="sh-homelab"
		data-hop={hopping || undefined}
		aria-label="homelab: show another machine"
		onclick={cycle}
		onpointerenter={() => (hopping = true)}
		onanimationend={landed}
		{@attach measure}
		>{#each [..."homelab"] as letter, i (i)}<span
				class="sh-letter"
				data-letter={letter}
				style:--i={i}>{letter}</span
			>{/each}</button
	>.
{/snippet}

{#snippet em(word: string, href: string)}
	<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- external docs -->
	<a class="sh-em" {href} target="_blank" rel="noopener noreferrer">{word}</a>
{/snippet}

{#snippet step1()}
	You can self-host any part of Tangled: repository hosting using {@render em(
		"knots",
		"https://tangled.org/docs/knots/self-hosting/"
	)}, CI using
	{@render em("spindles", "https://tangled.org/docs/spindles/self-hosting/")}, or custom clients.
{/snippet}

{#snippet step2()}
	Grab your software of choice using our official NixOS module or Docker images.
{/snippet}

{#snippet step3()}
	Plop that onto your VPS or homelab and you are off to the races!
{/snippet}
