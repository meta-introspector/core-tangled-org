<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

{#each ["-top-1 -left-1", "-top-1 -right-1", "-bottom-1 -left-1", "-right-1 -bottom-1"] as corner (corner)}
	<span
		class="pointer-events-none absolute z-10 size-2 border border-foreground-default bg-background-default {corner}"
		aria-hidden="true"
	></span>
{/each}
