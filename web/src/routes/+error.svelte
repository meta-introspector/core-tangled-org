<script lang="ts">
	import { page } from "$app/state";
	import ErrorPage from "#lib/components/shell/ErrorPage.svelte";
</script>

<ErrorPage status={page.status} message={page.error?.message} />
