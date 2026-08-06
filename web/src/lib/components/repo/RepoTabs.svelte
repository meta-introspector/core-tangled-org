<script lang="ts">
	import Tabs from "$lib/components/ui/Tabs.svelte";
	import { repoTabs } from "./tabs";
	import type { RepoCounts, RepoInfo } from "./types";

	interface Props {
		repo: RepoInfo;
		counts: RepoCounts;
		active: string;
	}

	let { repo, counts, active }: Props = $props();

	const tabs = $derived(repoTabs(repo, counts));
</script>

<Tabs overlapBottom={true} {tabs} {active} label="repository sections" />
