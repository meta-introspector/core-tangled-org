<script lang="ts">
	import { dev } from "$app/environment";
	import { page } from "$app/state";
	import PinnedRepositories from "$lib/components/profile/PinnedRepositories.svelte";
	import type { RepoCardData } from "$lib/components/profile/types";

	interface Props {
		pinned: RepoCardData[];
		handle: string;
	}

	let { pinned, handle }: Props = $props();

	const repositoriesHref = $derived(
		`/${handle}?${new URLSearchParams({
			tab: "repos",
			...(dev && page.url.searchParams.get("preview") === "organization"
				? { preview: "organization" }
				: {})
		})}`
	);
</script>

<div class="grid gap-x-md gap-y-xl p-md md:grid-cols-2">
	<!-- TODO: language logic -->

	<div class="md:col-span-2">
		<PinnedRepositories repositories={pinned} {handle} href={repositoriesHref} />
	</div>
</div>
