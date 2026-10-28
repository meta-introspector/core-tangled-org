<script lang="ts">
	import Check from "$icon/check";
	import UserKey from "$icon/user-key";
	import Button from "#lib/components/ui/Button.svelte";
	import FormStep from "#lib/components/ui/FormStep.svelte";

	interface Props {
		number: number;
		authorized: boolean;
		// the migrator refused a grant it had, so it has to be given a new one
		again?: boolean;
		disabled?: boolean;
		onAuthorize: () => void;
	}

	let { number, authorized, again = false, disabled = false, onAuthorize }: Props = $props();
</script>

<FormStep
	step={number}
	title="Authorize the migrator"
	description="The migrator needs your permission to create the imported repositories in your account."
	class={disabled && !authorized ? "pointer-events-none opacity-50" : undefined}
>
	{#if again}
		<p class="mb-sm typography-paragraph-small text-foreground-danger">
			The migrator lost access to your account. Authorize it again to keep migrating.
		</p>
	{/if}
	<div class="flex flex-wrap items-center gap-md" aria-disabled={disabled && !authorized}>
		<Button disabled={disabled || authorized} onclick={onAuthorize} icon={UserKey}>
			Authorize the migrator
		</Button>
		{#if authorized}
			<span
				role="status"
				class="flex items-center gap-2xs typography-paragraph-small text-foreground-success"
			>
				<Check class="size-4" aria-hidden="true" />Migrator authorized
			</span>
		{/if}
	</div>
</FormStep>
