<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script module lang="ts">
	const DESCRIPTION =
		"Tangled is your open, federated code forge for the next decade. Host your code anywhere, review in stacks and run CI on your own machines.";

	export const landingMeta = {
		title: "Tangled · Your code forge for the next decade",
		description: DESCRIPTION,
		canonical: "https://tangled.org",
		image: "https://assets.tangled.network/og-landing.png",
		video: "https://assets.tangled.network/blog/forge/og.mp4",
		jsonLd: {
			"@context": "https://schema.org",
			"@type": "WebApplication",
			name: "Tangled",
			url: "https://tangled.org",
			applicationCategory: "DeveloperApplication",
			operatingSystem: "All",
			description: DESCRIPTION
		}
	};
</script>

<script lang="ts">
	import { createBobbinClient } from "#lib/api/client.ts";
	import { loadLiveActivity } from "#lib/components/landing/hero/activity.ts";
	import type { Notification } from "#lib/components/landing/hero/notifications.ts";
	import Landing from "#lib/components/landing/Landing.svelte";
	import {
		loadLiveUpdates,
		resolveAuthorDids,
		type Update
	} from "#lib/components/landing/updates/updates.ts";

	let { bobbinUrl }: { bobbinUrl: string } = $props();

	let activity = $state<Notification[] | null>();
	let updates = $state<Update[] | null>();

	$effect(() => {
		const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
		void loadLiveActivity(ctx).then((live) => (activity = live));
		void loadLiveUpdates(fetch).then((live) => {
			updates = live;
			if (updates) resolveAuthorDids(ctx, updates);
		});
	});
</script>

<Landing {activity} {updates} />
