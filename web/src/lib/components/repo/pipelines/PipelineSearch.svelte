<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const pipelineSearch = tv({
		slots: {
			form: "flex w-full",
			field: "relative flex w-full items-center",
			input: "size-full",
			clear: "absolute right-0.5"
		},
		variants: {
			filled: {
				true: { input: "pr-9" },
				false: {}
			}
		},
		defaultVariants: {
			filled: false
		}
	});
</script>

<script lang="ts">
	import { page } from "$app/state";
	import MagnifyingGlass from "$icon/magnifying-glass";
	import Cross from "$icon/cross";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import type { PipelineFilter } from "#lib/components/repo/pipelines/pipeline.ts";

	interface Props {
		filter: PipelineFilter;
	}

	let { filter }: Props = $props();

	let form: HTMLFormElement;
	let value = $state(page.url.searchParams.get("q") ?? "");

	const clear = () => {
		value = "";
		form.requestSubmit();
	};

	const classes = $derived(pipelineSearch({ filled: value !== "" }));
</script>

<form bind:this={form} class={classes.form()} method="GET">
	{#if filter !== "all"}
		<input type="hidden" name="trigger" value={filter} />
	{/if}

	<div class={classes.field()}>
		<Input
			bind:value
			type="text"
			name="q"
			placeholder="Search pipelines..."
			aria-label="Search pipelines"
			iconLeft={MagnifyingGlass}
			class={classes.input()}
		/>
		{#if value}
			<Button
				type="button"
				variant="ghost"
				icon={Cross}
				onclick={clear}
				aria-label="Clear search"
				class={classes.clear()}
			/>
		{/if}
	</div>
</form>
