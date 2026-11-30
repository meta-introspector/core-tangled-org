<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import type { Snippet } from "svelte";
	import StatusPending from "$icon/status-pending";
	import IssueDone from "$icon/issue-done";
	import Spinner from "$icon/spinner";
	import type { StepState } from "#lib/components/landing/features/ci.svelte.ts";

	/*
	 * One workflow step: its mark (waiting, spinning, ticked off with a pop) and its name, with
	 * anything after it. Sized by the visual through
	 * --step-size and --step-gap (ci.css).
	 */
	interface Props {
		name: string;
		state: StepState;
		/** Extra class, for the visual's own layout and entrance. */
		class?: string;
		/** Row index, for a staggered entrance. */
		i?: number;
		children?: Snippet;
	}

	let { name, state, class: className, i, children }: Props = $props();

	const Mark = $derived({ "": StatusPending, run: Spinner, ok: IssueDone }[state]);
</script>

<span class={["ci-step", state, className]} style:--i={i}>
	<Mark class="ci-mark" aria-hidden="true" />
	<span class="ci-name">{name}</span>
	{@render children?.()}
</span>
