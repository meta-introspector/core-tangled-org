<script lang="ts">
	import { hasPrivateRepos } from "#lib/featurePreviews.ts";
	import { page } from "$app/state";
	import RepoPublicationRecovery from "#lib/components/settings/RepoPublicationRecovery.svelte";
	import ErrorPage from "#lib/components/shell/ErrorPage.svelte";

	// the root error page loses route params on client navigation, read the path instead
	const parts = $derived(page.url.pathname.match(/^\/([^/]+)\/([^/]+)\/?$/));
	const handle = $derived(page.params.handle ?? parts?.[1]);
	const repo = $derived(page.params.repo ?? parts?.[2]);
</script>

{#if page.status === 404 && handle && repo && page.data.publicConfig && hasPrivateRepos(page.data)}
	<RepoPublicationRecovery
		identifier={handle}
		name={repo}
		bobbinUrl={page.data.publicConfig.bobbinUrl}
		delegationDid={page.data.publicConfig.delegationDid}
	/>
{/if}

<ErrorPage
	status={page.error?.code === "SpaceUpdating" ? page.error.status : page.status}
	message={page.error?.message}
	code={page.error?.code}
/>
