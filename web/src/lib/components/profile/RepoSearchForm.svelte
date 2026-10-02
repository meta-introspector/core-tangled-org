<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import Input from "$lib/components/ui/Input.svelte";
	import { buttonIcon } from "$lib/components/ui/Button.svelte";
	import Search from "$icon/search";
	import X from "$icon/x";

	let queryValue = $derived(page.url.searchParams.get("q") ?? "");
	const hasQuery = $derived(queryValue.length > 0);
</script>

<form class="relative mb-sm flex" method="GET">
	<input type="hidden" name="tab" value="repos" />
	<div class="relative flex flex-1">
		<Input
			name="q"
			bind:value={queryValue}
			placeholder="Search repositories..."
			class="flex-1 rounded-l rounded-r-none pr-3xl pl-sm"
		/>
		<a
			href={resolve(`${page.url.pathname}?tab=repos` as "/")}
			class={[
				"absolute top-1/2 right-3 -translate-y-1/2 text-foreground-subtle hover:text-foreground-default",
				hasQuery ? "block" : "hidden"
			]}
		>
			<X class={buttonIcon({ size: "regular" })} />
		</a>
	</div>
	<button
		type="submit"
		class="flex size-8 items-center justify-center rounded-r-md border border-l-0 border-border-default bg-background-default text-foreground-subtle hover:bg-background-subtle hover:text-foreground-default"
	>
		<Search class={buttonIcon({ size: "regular" })} />
	</button>
</form>
