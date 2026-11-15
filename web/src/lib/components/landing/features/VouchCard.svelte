<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import "#lib/components/landing/features/vouch.css";
	import { play as cue } from "#lib/components/landing/sound.ts";
	import { untrack } from "svelte";
	import { prefersReducedMotion } from "svelte/motion";
	import { fade } from "svelte/transition";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Shield from "$icon/shield";
	import { getGuest } from "#lib/components/landing/guest.svelte.ts";
	import { Live } from "#lib/components/landing/live.svelte.ts";

	/*
	 * Combat LLM spam: a PR thread as skewed hairline bubbles. It plays itself
	 * once it's on screen, like a chat — each new line pops in at the bottom and pushes the
	 * thread up — then it's your call: vouch for oppi.li,
	 * or denounce them and close the pull request. Once you've picked, a click anywhere on it
	 * clears the thread, bottom line first, and plays it again with the other answer: a good
	 * one and a careless one, taking turns.
	 */

	const guest = getGuest();

	/** 0 nothing · 1 PR opened · 2 your question · 3 their answer · 4 your move. */
	/** The stage's width: the thread's 372px plane scales down to fit a narrower one. */
	let width: number | undefined = $state();
	let step = $state(0);
	let verdict = $state<"vouched" | "denounced" | null>(null);
	let clearing = $state(false);
	const REPLIES = ["off by one, test added", "idk, i just asked AI"];
	let reply = $state(0);
	/* It plays once it's well on screen — and on /d, only while its beat is open. */
	const live = new Live(0.6);
	$effect(() => {
		if (live.running) untrack(play);
	});

	/* How far back along the plane's up axis the thread sits at each step, so the newest line
     lands near the bottom left of the stage. */
	const LIFT = [192, 192, 100, 50, 0];

	function play() {
		if (step) return;
		if (prefersReducedMotion.current) {
			step = 4;
			return;
		}
		step = 1;
		guest.later(() => (step = 2), 1000);
		guest.later(() => (step = 3), 2100);
		guest.later(() => (step = 4), 3100);
	}

	/* The clear: each line leaves --i × 60ms after the one below it (see .vc-feed.clearing);
     the last of eight is gone by 7 × 60 + 280ms. A beat of empty stage, then it replays. */
	function replay() {
		if (clearing) return;
		cue("type", { theme: "press" });
		clearing = true;
		guest.later(() => {
			clearing = false;
			verdict = null;
			reply = (reply + 1) % REPLIES.length;
			step = 0;
		}, 700);
		guest.later(play, 1000);
	}

	function vouch() {
		verdict = "vouched";
		cue("success");
		guest.markDone("vouch");
		guest.ev("vouch", "you", "vouched for oppi.li", { shield: true });
	}

	function denounce() {
		verdict = "denounced";
		cue("warning");
		guest.markDone("vouch");
		guest.ev("vouch", "you", "denounced oppi.li", {
			sub: "maintainers in your circle will see this"
		});
	}
</script>

<div class="vc" bind:clientWidth={width} {@attach live.watch}>
	<!-- Laid flat in iso like the notifications: each piece sits on its own
       centre in a 372 × 282 stage. Read top-down: the PR opening, your question, their answer
       under it, then your move — the buttons hold the slot the verdict lines take once you've
       picked. --i ranks each piece from the bottom, for the staggered clear. -->
	<div class="vc-thread" aria-live="polite" style:--z={width ? Math.min(1, width / 372) : 1}>
		<div
			class={["vc-feed", !step && "idle", clearing && "clearing"]}
			style:--lift="{LIFT[step]}px"
		>
			{#if step >= 1}
				<div class="vc-at at" style:--x="162px" style:--i={7} style:--y="5.6px">
					<GitPullRequest class="vc-sys composite" aria-hidden="true" />
				</div>
				<div class="vc-at at" style:--x="244.9px" style:--i={6} style:--y="34.5px">
					<div class="vc-sys composite"><b>oppi.li</b> opened a pull request</div>
				</div>
			{/if}
			{#if step >= 2}
				<div
					class="vc-at at pop"
					style:--x="253.7px"
					style:--i={5}
					style:--y="114.1px"
					style:--o="right bottom"
				>
					<div class="vc-b mine composite glint">
						<span>How does this PR fix the bug?</span>
					</div>
				</div>
			{/if}
			{#if step >= 3}
				<div
					class="vc-at at pop"
					style:--x="82.7px"
					style:--i={4}
					style:--y="117.6px"
					style:--o="left bottom"
				>
					<div class="vc-b theirs composite glint">
						<span>{REPLIES[reply]}</span>
					</div>
				</div>
				{#if verdict}
					<div class="vc-at at" style:--x="139.4px" style:--i={3} style:--y="154.4px">
						<span
							class={["vc-shield composite", verdict === "denounced" && "bad"]}
							role="img"
							aria-label={verdict}
						>
							<Shield aria-hidden="true" />
						</span>
					</div>
				{/if}
			{/if}
			{#if step >= 4 && !verdict}
				<div
					class="vc-at at pop"
					style:--x="73.7px"
					style:--y="203.4px"
					style:--o="left bottom"
					out:fade={{ duration: 120 }}
				>
					<button type="button" class="vc-btn composite glint" onclick={vouch}>
						<span>Vouch for <i>oppi.li</i></span>
					</button>
				</div>
				<div
					class="vc-at at pop"
					style:--x="193.7px"
					style:--y="244.7px"
					style:--o="left bottom"
					style:--d="80ms"
					out:fade={{ duration: 120 }}
				>
					<button type="button" class="vc-btn bad composite glint" onclick={denounce}>
						<span>Denounce</span>
					</button>
				</div>
			{/if}
			{#if verdict === "denounced"}
				<div class="vc-at at" style:--x="65.7px" style:--i={2} style:--y="171.4px">
					<GitPullRequestClosed class="vc-sys composite" aria-hidden="true" />
				</div>
				<div class="vc-at at" style:--x="146.7px" style:--i={1} style:--y="199.7px">
					<div class="vc-sys composite"><b>You</b> closed this pull request</div>
				</div>
				<div class="vc-at at" style:--x="126.6px" style:--i={0} style:--y="213.3px">
					<div class="vc-sys d composite"><b>You</b> <em>denounced</em> oppi.li</div>
				</div>
			{:else if verdict === "vouched"}
				<div class="vc-at at" style:--x="146.7px" style:--i={1} style:--y="199.7px">
					<div class="vc-sys v composite"><b>You</b> <em>vouched</em> for oppi.li</div>
				</div>
			{/if}
		</div>
	</div>
	{#if verdict}
		<button type="button" class="vc-replay" aria-label="Play again" onclick={replay}></button>
	{/if}
</div>
