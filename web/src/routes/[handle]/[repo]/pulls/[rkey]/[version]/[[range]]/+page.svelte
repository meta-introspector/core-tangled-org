<script lang="ts">
	import type { PageData } from "./$types";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { ComponentProps } from "svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { trackVisit } from "#lib/components/timeline/recents.svelte.ts";
	import PullViewSkeleton from "#routes/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]/PullViewSkeleton.svelte";
	import PullViewPage from "#routes/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]/PullViewPage.svelte";

	type LoadedPullViewData = Awaited<ComponentProps<typeof PullViewPage>["data"]>;

	let { data }: { data: PageData } = $props();

	trackVisit(async () => {
		const [repo, { pull }] = await Promise.all([data.repo, data.pullPage]);
		return {
			kind: "pull",
			ownerHandle: repo.ownerHandle,
			repoName: repo.name,
			title: pull.title,
			rkey: pull.rkey,
			state: pull.state
		};
	});

	$effect(() => {
		void Promise.resolve(data.page).then((loaded) => {
			if ("redirectTo" in loaded) {
				void goto(resolve(loaded.redirectTo as "/"), { replaceState: true });
			}
		});
	});
</script>

<Skeleton data={data.page} errorMessage={rethrow}>
	{#snippet skeleton()}
		<PullViewSkeleton />
	{/snippet}
	{#snippet children(loaded)}
		{#if !("redirectTo" in loaded)}
			<PullViewPage data={{ ...data, ...loaded } as LoadedPullViewData} />
		{/if}
	{/snippet}
</Skeleton>
