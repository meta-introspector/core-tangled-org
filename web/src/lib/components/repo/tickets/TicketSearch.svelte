<script lang="ts">
	import { page } from "$app/state";
	import Search from "$icon/search";
	import X from "$icon/x";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";

	interface Props {
		isPull?: boolean;
	}

	let { isPull = false }: Props = $props();

	const label = $derived(isPull ? "Search pull requests" : "Search issues");

	let form: HTMLFormElement;
	let value = $state(page.url.searchParams.get("q") ?? "");

	const clear = () => {
		value = "";
		form.requestSubmit();
	};
</script>

<form bind:this={form} class="flex w-full min-w-0" method="GET">
	<div class="relative flex w-full items-center">
		<Input
			bind:value
			type="text"
			name="q"
			placeholder="{label}..."
			aria-label={label}
			iconLeft={Search}
			class={value ? "h-full w-full pr-9" : "h-full w-full"}
		/>
		{#if value}
			<Button
				type="button"
				variant="ghost"
				icon={X}
				onclick={clear}
				aria-label="Clear search"
				class="absolute right-1"
			/>
		{/if}
	</div>
</form>
