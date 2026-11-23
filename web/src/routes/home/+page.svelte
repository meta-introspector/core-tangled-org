<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import LiveLanding, { landingMeta } from "#lib/components/landing/LiveLanding.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
</script>

<Meta {...landingMeta} />

<LiveLanding bobbinUrl={data.publicConfig.bobbinUrl} />
