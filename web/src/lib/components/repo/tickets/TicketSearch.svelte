<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { DEFAULT_QUERY } from "#lib/ticketQuery.ts";
	import TicketQueryInput from "#lib/components/repo/tickets/TicketQueryInput.svelte";

	interface Props {
		/** the query of the list */
		query: string;
		isPull?: boolean;
		labels?: readonly string[];
		error?: string | null;
	}

	let { query, isPull = false, labels = [], error = null }: Props = $props();

	const label = $derived(isPull ? "Search pull requests" : "Search issues");

	let value = $derived(query);

	const reset = async () => {
		await goto(resolve(page.url.pathname as "/"), { reset: false });
		value = `${DEFAULT_QUERY} `;
	};
</script>

<form class="flex w-full min-w-0" method="GET" role="search">
	<TicketQueryInput
		bind:value
		{label}
		{labels}
		{isPull}
		viewer={page.data.auth ?? undefined}
		error={value.trim() === query.trim() ? error : null}
		resetTo={DEFAULT_QUERY}
		onclear={() => void reset()}
	/>
</form>
