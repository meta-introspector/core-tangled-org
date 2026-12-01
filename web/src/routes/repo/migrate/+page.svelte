<script lang="ts">
	import { hasPrivateRepos } from "#lib/featurePreviews.ts";
	import { onMount } from "svelte";
	import { resolve } from "$app/paths";
	import Meta from "#lib/components/seo/Meta.svelte";
	import GitHubImporter from "#lib/components/import/GitHubImporter.svelte";
	import MethodPicker from "#lib/components/import/MethodPicker.svelte";
	import UrlImporter from "#lib/components/import/UrlImporter.svelte";
	import { URL_IMPORT_DRAFT } from "#lib/components/import/UrlRepoImporter.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
	import { getPreferences } from "#lib/api/preferences.ts";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
	const canBePrivate = $derived(hasPrivateRepos(data));
	let source = $state<"github" | "url">("github");
	onMount(() => {
		if (sessionStorage.getItem(URL_IMPORT_DRAFT)) source = "url";
	});

	const auth = getAuth();
	const user = $derived(auth.currentUser);
	const knots = $derived.by(async () => {
		const saved = user
			? await auth
					.agentFor(user.did, { relogin: false })
					.then((agent) => getPreferences(createAuthenticatedBobbinClient(auth, agent)))
					.then((prefs) => prefs.knots)
					.catch(() => [])
			: [];
		return [
			...new Set([data.publicConfig.primaryKnotHostname ?? "", ...saved].filter(Boolean))
		];
	});
</script>

{#snippet methodStep()}
	<FormStep step={1} title="Method" description="Where the repository is coming from.">
		<MethodPicker value={source} onSelect={(v) => (source = v)} />
	</FormStep>
{/snippet}

<Meta noindex title="Migrate repositories" />

<div class="mx-auto flex w-full max-w-page flex-col gap-xl px-md py-4xl">
	<div class="flex flex-col gap-sm px-xl py-xs">
		<h1 class="typography-heading-4 font-bold text-foreground-default">Migrate repositories</h1>
		<span>
			<p class="mb-2xs typography-paragraph-small text-foreground-subtle">
				Bring existing repositories and their history over to Tangled. Migrations run in the
				background, so you can leave this page once they start.
			</p>
			<p class="typography-paragraph-small text-foreground-subtle">
				You can also
				<a class="underline" href={resolve("/repo/new")}>create a new repository</a> instead.
			</p>
		</span>
	</div>

	<Card padding="none" class="p-xl">
		{#if source === "github"}
			<GitHubImporter
				{knots}
				{canBePrivate}
				migratorUrl={data.publicConfig.migratorUrl}
				delegationDid={data.publicConfig.delegationDid}
				method={methodStep}
			/>
		{:else}
			<UrlImporter
				{knots}
				{canBePrivate}
				migratorUrl={data.publicConfig.migratorUrl}
				delegationDid={data.publicConfig.delegationDid}
				method={methodStep}
			/>
		{/if}
	</Card>
</div>
