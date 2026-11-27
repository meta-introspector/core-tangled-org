<script lang="ts">
	import { page } from "$app/state";
	import ErrorPage from "#lib/components/shell/ErrorPage.svelte";
</script>

<ErrorPage
	status={page.error?.code === "SpaceUpdating" ? page.error.status : page.status}
	message={page.error?.message}
	code={page.error?.code}
/>
