<script lang="ts">
	import { dev } from "$app/env";
	import { page } from "$app/state";
	import PinnedRepositories from "#lib/components/profile/PinnedRepositories.svelte";
	import type { RepoCardData } from "#lib/components/profile/types.ts";

	interface Props {
		pinned: RepoCardData[];
		actor: string;
	}

	let { pinned, actor }: Props = $props();

	const repositoriesHref = $derived(
		`/${actor}?${new URLSearchParams({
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
		<PinnedRepositories repositories={pinned} {actor} href={repositoriesHref} />
	</div>
</div>
