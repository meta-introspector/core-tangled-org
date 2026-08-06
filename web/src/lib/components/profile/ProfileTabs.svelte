<script lang="ts">
	import Tabs from "$lib/components/ui/Tabs.svelte";
	import { profileTabs } from "./tabs/defs";
	import type { ProfileCounts } from "./types";

	interface Props {
		handle: string;
		active: string;
		counts: ProfileCounts;
	}

	let { handle, active, counts }: Props = $props();

	const tabs = $derived(profileTabs(handle, counts));
</script>

<Tabs {tabs} {active} overlapBottom={true} label="profile sections" />
