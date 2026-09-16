<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import Building from "$icon/building-2";
	import X from "$icon/x";
	import { getAuth } from "$lib/auth.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import FormActions from "$lib/components/settings/FormActions.svelte";
	import FormRow from "$lib/components/settings/FormRow.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";

	interface Props {
		layout?: "stacked" | "row";
		cancelHref?: string;
		class?: string;
	}

	let { layout = "stacked", cancelHref, class: className }: Props = $props();

	const HANDLE = /^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$/i;

	const auth = getAuth();
	const user = $derived(auth.currentUser);
	const accountOptions = $derived(
		auth.accounts.length > 0
			? auth.accounts.map((account) => ({ value: account.did, label: account.handle }))
			: user
				? [{ value: user.did, label: user.handle }]
				: []
	);

	let picked = $state("");
	const accountDid = $derived(
		accountOptions.some((option) => option.value === picked)
			? picked
			: (accountOptions.find((option) => option.value === auth.currentDid)?.value ??
					accountOptions[0]?.value ??
					"")
	);

	let handle = $state("");
	const valid = $derived(HANDLE.test(handle.trim()));

	const submit = () => goto(resolve(`/${handle.trim()}/welcome` as "/"));
</script>

{#snippet field()}
	<div
		class="flex w-full items-stretch rounded-sm border border-border-default bg-background-default transition-colors focus-within:border-border-strong focus-within:ring-1 focus-within:ring-border-strong"
	>
		<Select
			options={accountOptions}
			value={accountDid}
			onSelect={(value) => (picked = value)}
			label="Account"
			class="shrink-0 border-r border-border-default [&_select]:w-auto [&_select]:rounded-none [&_select]:border-0 [&_select]:bg-transparent [&_select]:focus-visible:ring-0"
		/>
		<Input
			id="organization-handle"
			bind:value={handle}
			placeholder="acme.tld"
			autocomplete="off"
			spellcheck="false"
			class="min-w-0 flex-1 rounded-none border-0 bg-transparent focus-within:ring-0"
		/>
	</div>
{/snippet}

<form
	class={className}
	onsubmit={(event) => {
		event.preventDefault();
		if (valid) void submit();
	}}
>
	{#if layout === "row"}
		<div class="flex w-full flex-col gap-4">
			<SettingsList padding="small">
				<FormRow label="Organization name" for="organization-handle">
					{@render field()}
				</FormRow>
			</SettingsList>
			<FormActions>
				{#if cancelHref}
					<Button href={resolve(cancelHref as "/")} icon={X}>Cancel</Button>
				{/if}
				<Button variant="primary" type="submit" icon={Building} disabled={!valid}>
					Create
				</Button>
			</FormActions>
		</div>
	{:else}
		<div class="flex w-full flex-col gap-2">
			<label
				for="organization-handle"
				class="typography-paragraph-small font-bold text-foreground-default"
			>
				Organization name
			</label>
			{@render field()}
			<p class="typography-paragraph-small text-foreground-subtle">
				Pick a handle you control, such as acme.tld. You can add members and repositories
				once it exists.
			</p>
			<div class="mt-4 flex justify-end">
				<Button variant="primary" type="submit" icon={Building} disabled={!valid}>
					Create organization
				</Button>
			</div>
		</div>
	{/if}
</form>
