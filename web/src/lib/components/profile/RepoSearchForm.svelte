<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import TicketQueryInput from "#lib/components/repo/tickets/TicketQueryInput.svelte";
	import { OWNED_REPO_DIALECT } from "#lib/repoQuery.ts";

	let queryValue = $derived(page.url.searchParams.get("q") ?? "");

	const clear = () => goto(resolve(`${page.url.pathname}?tab=repos` as "/"), { reset: false });
</script>

<form class="mb-sm flex w-full" method="GET" role="search">
	<input type="hidden" name="tab" value="repos" />
	<TicketQueryInput
		bind:value={queryValue}
		label="Search repositories"
		placeholder="Search repositories..."
		dialect={OWNED_REPO_DIALECT}
		onclear={() => void clear()}
	/>
</form>
