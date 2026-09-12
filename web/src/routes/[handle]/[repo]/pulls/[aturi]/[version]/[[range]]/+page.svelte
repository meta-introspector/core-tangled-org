<script lang="ts">
	import type { PageData } from "./$types";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { ComponentProps } from "svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import repoPullsPullviewpageSkeletonFixture from "$lib/bones/repo-pulls-pullviewpage--skeleton-fixture.bones.json";
	import PullViewPage from "$routes/[handle]/[repo]/pulls/[aturi]/[version]/[[range]]/PullViewPage.svelte";

	type LoadedPullViewData = Awaited<ComponentProps<typeof PullViewPage>["data"]>;

	let { data }: { data: PageData } = $props();

	const page = $derived(Promise.resolve(data.page).then((loaded) => ({ ...data, ...loaded })));

	$effect(() => {
		void Promise.resolve(data.page).then((loaded) => {
			if ("redirectTo" in loaded) {
				void goto(resolve(loaded.redirectTo as "/"), { replaceState: true });
			}
		});
	});
</script>

<Pending>
	{#snippet skeleton()}
		<Bones
			capture={repoPullsPullviewpageSkeletonFixture}
			fixedRightWidth={336}
			fixedRightGap={16}
		/>
	{/snippet}
	{@const loaded = await page}
	{#if !("redirectTo" in loaded)}
		<PullViewPage data={loaded as LoadedPullViewData} />
	{/if}
</Pending>
