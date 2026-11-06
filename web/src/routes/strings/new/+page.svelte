<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import LineSquiggle from "$icon/line-squiggle";
	import { goto } from "$app/navigation";
	import type { ResolvedPathname } from "$app/types";
	import StringForm from "#lib/components/strings/StringForm.svelte";
	import { pingIndexNow } from "#lib/api/indexnow.ts";

	let { data } = $props();

	const handleSaved = async (rkey: string, handle: string) => {
		pingIndexNow(`https://tangled.org/strings/${handle}/${rkey}`);
		await goto(`/strings/${handle}/${rkey}` as ResolvedPathname);
	};
</script>

<Meta noindex title="New string" />

<div class="mx-auto w-full max-w-page px-md py-4xl desktop:max-w-hero">
	<div class="flex flex-col gap-xs p-xs">
		<h1 class="inline-flex items-center gap-xs typography-heading-4 text-foreground-default">
			<LineSquiggle />
			Create a new string
		</h1>
		<p class="text-foreground-muted">Store and share code snippets with ease.</p>
	</div>

	<div class="mt-md">
		<StringForm mode="create" bobbinUrl={data.publicConfig.bobbinUrl} onsaved={handleSaved} />
	</div>
</div>
