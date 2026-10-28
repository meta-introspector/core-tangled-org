<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import ArrowRight from "$icon/arrow-right";
	import Building from "$icon/building-2";
	import TriangleAlert from "$icon/triangle-alert";
	import X from "$icon/x";
	import { createAction } from "#lib/action.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createOrg, type CreatedOrg } from "#lib/api/orgCreate.ts";
	import { isValidSubdomain } from "#lib/subdomain.ts";
	import AccountSelector from "#lib/components/auth/AccountSelector.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";

	interface Props {
		layout?: "stacked" | "row";
		cancelHref?: string;
		class?: string;
	}

	let { layout = "stacked", cancelHref, class: className }: Props = $props();

	const NAME_RULES = "Use 4–63 lowercase letters, digits, or hyphens.";
	const SUFFIX_EXPLANATION =
		"Tangled hosts organization accounts on this domain, so every handle ends with it. You choose the part before it, and the ending stays fixed.";

	const auth = getAuth();
	const user = $derived(auth.currentUser);
	const accounts = $derived(
		auth.accounts.length > 0
			? auth.accounts
			: user
				? [{ did: user.did, handle: user.handle, addedAt: 0 }]
				: []
	);

	let picked = $state("");
	const accountDid = $derived(
		accounts.some((account) => account.did === picked)
			? picked
			: (accounts.find((account) => account.did === auth.currentDid)?.did ??
					accounts[0]?.did ??
					"")
	);
	let label = $state("");
	const valid = $derived(isValidSubdomain(label.trim()) && accountDid !== "");
	const handle = $derived(label.trim());

	const delegation = $derived({
		serviceUrl: (page.data.publicConfig?.delegationUrl as string | undefined) ?? "",
		serviceDid: page.data.publicConfig?.delegationDid as string | undefined,
		handleDomain: page.data.publicConfig?.delegationHandleDomain as string | undefined
	});

	let created = $state<CreatedOrg>();

	const enter = (org: { handle: string }) =>
		goto(resolve(`/organizations/${org.handle}/welcome` as "/"));

	const action = createAction(
		async () => {
			const owner = accounts.find((account) => account.did === accountDid);
			if (!owner) throw new Error("Sign in to create an organization.");
			const agent = await auth.agentFor(owner.did);
			const org = await createOrg(agent, handle, delegation, created);
			if (org.warnings.length > 0) {
				created = org;
				return;
			}
			await enter(org);
		},
		(cause) =>
			cause instanceof TypeError
				? "Unable to reach Tangled. Check your connection and try again."
				: cause instanceof Error
					? cause.message
					: String(cause)
	);

	const submit = () => {
		if (!action.loading) void action.run();
	};

	const proceed = () => {
		if (created) void enter(created);
	};
</script>

{#snippet field()}
	<div
		class="flex w-full items-stretch rounded-md border border-border-default bg-background-default transition-colors focus-within:border-border-strong focus-within:ring-1 focus-within:ring-border-strong"
	>
		<Input
			id="organization-handle"
			bind:value={label}
			placeholder="acme"
			autocomplete="off"
			spellcheck="false"
			disabled={action.loading || created !== undefined}
			class="min-w-0 flex-1 rounded-none border-0 bg-transparent focus-within:ring-0"
		/>
		{#if delegation.handleDomain}
			<Tooltip content={SUFFIX_EXPLANATION} class="shrink-0">
				<button
					type="button"
					class="flex items-center border-l border-border-default px-xs text-foreground-muted"
				>
					<span class="truncate">.{delegation.handleDomain}</span>
				</button>
			</Tooltip>
		{/if}
	</div>
{/snippet}

{#snippet owner()}
	{#if accounts.length > 1}
		<AccountSelector
			{accounts}
			bind:value={() => accountDid, (did) => (picked = did)}
			label={false}
			group="organization-creation"
			disabled={action.loading || created !== undefined}
			class="w-full min-w-0"
			triggerClass="w-full [&>span]:w-full"
			matchTriggerWidth
		/>
	{/if}
{/snippet}

{#snippet feedback()}
	{#if created}
		<div
			class="rounded-md border border-border-default bg-background-warning-subtle px-sm py-xs typography-paragraph-small text-foreground-warning-strong"
			role="status"
		>
			<div class="flex items-start gap-xs">
				<TriangleAlert
					class="mt-3xs size-4 shrink-0 text-foreground-warning"
					aria-hidden="true"
				/>
				<div class="min-w-0">
					<p>
						{created.handle} was created, but its setup didn't finish. Retry setup to complete
						it.
					</p>
					<ul class="mt-2xs list-disc pl-lg">
						{#each created.warnings as warning, index (index)}
							<li>{warning}</li>
						{/each}
					</ul>
				</div>
			</div>
		</div>
	{/if}
	<ErrorAlert label={action.error} />
{/snippet}

{#snippet primary()}
	<Button
		variant="primary"
		type="submit"
		icon={created ? ArrowRight : action.loading ? undefined : Building}
		iconSide={created ? "right" : "left"}
		aria-busy={action.loading}
		disabled={action.loading || (!created && !valid)}
	>
		{#if action.loading}
			<Spinner class="size-4" />
			Creating organization…
		{:else if created}
			Retry setup
		{:else}
			Create organization
		{/if}
	</Button>
{/snippet}

<form
	class={className}
	onsubmit={(event) => {
		event.preventDefault();
		submit();
	}}
>
	{#if layout === "row"}
		<div class="flex w-full flex-col gap-md">
			<SettingsList padding="small">
				<FormRow
					label="Organization name"
					description={NAME_RULES}
					for="organization-handle"
				>
					{@render field()}
				</FormRow>
				{#if accounts.length > 1}
					<FormRow label="Owner">
						{@render owner()}
					</FormRow>
				{/if}
			</SettingsList>
			{@render feedback()}
			<FormActions>
				{#if cancelHref}
					<Button href={resolve(cancelHref as "/")} icon={X}>Cancel</Button>
				{/if}
				{#if created}
					<Button type="button" onclick={proceed} disabled={action.loading}>
						Continue to organization
					</Button>
				{/if}
				{@render primary()}
			</FormActions>
		</div>
	{:else}
		<div class="flex w-full flex-col gap-xs">
			<Field label="Organization name" subtitle={NAME_RULES} for="organization-handle">
				{@render field()}
			</Field>
			{#if accounts.length > 1}
				<Field
					label="Owner"
					subtitle="The account that will own this organization."
					class="mt-xs"
				>
					{@render owner()}
				</Field>
			{/if}
			<div class="mt-md flex flex-col gap-md">
				{@render feedback()}
				<div class="flex justify-end gap-sm">
					{#if created}
						<Button type="button" onclick={proceed} disabled={action.loading}>
							Continue to organization
						</Button>
					{/if}
					{@render primary()}
				</div>
			</div>
		</div>
	{/if}
</form>
