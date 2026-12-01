<script lang="ts">
	// story-only frame: the app topbar over the real settings layout, for full-page captures
	import type { Snippet } from "svelte";
	import type { Did } from "@atcute/lexicons/syntax";
	import Topbar from "#lib/components/shell/Topbar.svelte";
	import SettingsLayout from "#routes/settings/+layout.svelte";
	import { mockAccounts } from "./MockAuth.svelte";

	let { children }: { children: Snippet } = $props();

	const user = { did: mockAccounts[0].did as Did, handle: mockAccounts[0].handle };
</script>

<div class="flex min-h-screen flex-col bg-background-canvas text-foreground-default">
	<header class="top-0 z-20 w-full bg-background-default">
		<Topbar variant="app" {user} accounts={[{ ...user, addedAt: 0 }]} />
	</header>
	<main class="grow">
		<SettingsLayout>{@render children()}</SettingsLayout>
	</main>
</div>
