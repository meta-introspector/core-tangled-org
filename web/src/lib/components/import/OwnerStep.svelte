<script lang="ts">
	import type { AuthAccount } from "#lib/auth.svelte.ts";
	import AccountSelector from "#lib/components/auth/AccountSelector.svelte";
	import FormStep from "#lib/components/ui/FormStep.svelte";

	interface Props {
		number: number;
		accounts: readonly AuthAccount[];
		value: string;
		group: string;
		disabled?: boolean;
	}

	let { number, accounts, value = $bindable(), group, disabled = false }: Props = $props();
</script>

<FormStep
	step={number}
	title="Choose an account to migrate into"
	description="The imported repositories will belong to this account."
	{disabled}
>
	<AccountSelector
		{accounts}
		bind:value
		label="Migrate into"
		{disabled}
		{group}
		class="w-fit max-w-full"
	/>
</FormStep>
