<script lang="ts">
	import Check from "$icon/check";
	import UserKey from "$icon/user-key";
	import Button from "$lib/components/ui/Button.svelte";
	import Step from "./Step.svelte";

	interface Props {
		number: number;
		authorized: boolean;
		disabled?: boolean;
		onAuthorize: () => void;
	}

	let { number, authorized, disabled = false, onAuthorize }: Props = $props();
</script>

<Step {number} title="Authorize the migrator" disabled={disabled && !authorized}>
	<p class="typography-paragraph-small text-foreground-muted">
		The migrator needs your permission to create the imported repositories in your account.
	</p>
	<div class="mt-4 flex items-center justify-end gap-4">
		{#if authorized}
			<span
				role="status"
				class="flex items-center gap-1.5 typography-paragraph-small text-foreground-success"
			>
				<Check class="size-4" aria-hidden="true" />Migrator authorized
			</span>
		{/if}
		<Button variant="primary" disabled={disabled || authorized} onclick={onAuthorize} icon={UserKey}>
			Authorize the migrator
		</Button>
	</div>
</Step>
