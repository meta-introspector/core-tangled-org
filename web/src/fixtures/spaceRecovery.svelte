<script lang="ts">
	import { page } from "$app/state";
	import ErrorPage from "#routes/+error.svelte";
	import { provideSpaceRecovery } from "#lib/components/repo/spaceRecovery.svelte.ts";

	provideSpaceRecovery();
</script>

{#if page.status >= 400}
	<ErrorPage />
{:else}
	<main data-testid="loadedRepo"></main>
{/if}
