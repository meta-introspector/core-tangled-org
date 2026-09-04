<script lang="ts">
	import LineSquiggle from "$icon/line-squiggle";
	import { goto } from "$app/navigation";
	import type { ResolvedPathname } from "$app/types";
	import StringForm from "$lib/components/strings/StringForm.svelte";
	import { pingIndexNow } from "$lib/api/indexnow";

	const handleSaved = async (rkey: string, handle: string) => {
		// TODO: indexnow send needs to happen after awaitRecord
		pingIndexNow(`https://tangled.org/strings/${handle}/${rkey}`);
		await goto(`/strings/${handle}/${rkey}` as ResolvedPathname);
	};
</script>

<svelte:head>
	<meta name="robots" content="noindex, nofollow" />
	<title>New string &middot; Tangled</title>
</svelte:head>

<div class="mx-auto w-full max-w-5xl px-4 py-12">
	<div class="flex flex-col gap-2 p-2">
		<h1 class="inline-flex items-center gap-2 typography-heading-4 text-foreground-default">
			<LineSquiggle />
			Create a new string
		</h1>
		<p class="text-foreground-muted">Store and share code snippets with ease.</p>
	</div>

	<div class="mt-4">
		<StringForm mode="create" onsaved={handleSaved} />
	</div>
</div>
