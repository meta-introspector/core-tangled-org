<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import Input from "$lib/components/ui/Input.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Search from "$icon/search";
	import X from "$icon/x";

	let queryValue = $derived(page.url.searchParams.get("q") ?? "");
	const hasQuery = $derived(queryValue.length > 0);
</script>

<form class="mb-sm flex w-full" method="GET">
	<input type="hidden" name="tab" value="repos" />
	<div class="relative flex w-full items-center">
		<Input
			name="q"
			type="text"
			bind:value={queryValue}
			placeholder="Search repositories..."
			aria-label="Search repositories"
			iconLeft={Search}
			class={hasQuery ? "h-full w-full pr-9" : "h-full w-full"}
		/>
		{#if hasQuery}
			<Button
				variant="ghost"
				icon={X}
				href={resolve(`${page.url.pathname}?tab=repos` as "/")}
				aria-label="Clear search"
				class="absolute right-1"
			/>
		{/if}
	</div>
</form>
