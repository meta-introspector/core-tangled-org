<script lang="ts">
	import { goto } from "$app/navigation";
	import type { ResolvedPathname } from "$app/types";
	import StringForm from "$lib/components/strings/StringForm.svelte";

	const handleSaved = async (rkey: string, handle: string) => {
		await goto(`/strings/${handle}/${rkey}` as ResolvedPathname);
	};
</script>

<svelte:head>
	<title>New string &middot; Tangled</title>
</svelte:head>

<div class="mx-auto w-full max-w-5xl px-4 py-12">
	<div class="p-2">
		<h1 class="typography-heading-4 font-bold text-foreground-default">Create a new string</h1>
		<p class="typography-paragraph-small text-foreground-subtle">
			Store and share code snippets with ease.
		</p>
	</div>

	<div class="mt-4">
		<StringForm mode="create" onsaved={handleSaved} />
	</div>
</div>
