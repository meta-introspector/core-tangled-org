<script lang="ts">
	import Cross from "$icon/cross";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import { envName } from "#lib/components/repo/pipelines/runWorkflow.ts";

	interface Props {
		id: string;
		key: string;
		value: string;
		error?: string;
		disabled?: boolean;
		onblur: () => void;
		onremove: () => void;
	}

	let {
		id,
		key = $bindable(),
		value = $bindable(),
		error,
		disabled = false,
		onblur,
		onremove
	}: Props = $props();

	const name = $derived(key.trim());
</script>

<div class="flex min-w-0 flex-col gap-1.5">
	<div class="grid grid-cols-[minmax(0,2fr)_minmax(0,3fr)_auto] items-center gap-xs">
		<Input
			{id}
			bind:value={key}
			placeholder="name"
			aria-label="Input name"
			aria-invalid={!!error}
			error={!!error}
			{disabled}
			autocapitalize="none"
			autocorrect="off"
			spellcheck={false}
			{onblur}
		/>
		<Input
			bind:value
			placeholder="value"
			aria-label="Value of {name || 'this input'}"
			{disabled}
			autocapitalize="none"
			autocorrect="off"
			spellcheck={false}
			enterkeyhint="done"
			{onblur}
		/>
		<Button
			variant="ghost"
			square
			icon={Cross}
			aria-label="Remove input"
			{disabled}
			onclick={onremove}
		/>
	</div>
	{#if error}
		<p class="typography-paragraph-small text-foreground-danger">{error}</p>
	{:else if name}
		<p class="typography-paragraph-small wrap-anywhere text-foreground-muted">
			<code class="typography-monospace-small">{envName(name)}</code>
		</p>
	{/if}
</div>
