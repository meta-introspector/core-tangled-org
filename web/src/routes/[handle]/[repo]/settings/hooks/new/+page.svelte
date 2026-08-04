<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { getAuth } from "$lib/auth.svelte";
	import { createAppviewClient } from "$lib/api/appview";
	import { createWebhook, WEBHOOK_EVENTS } from "$lib/api/webhooks";
	import { createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import FormRow from "$lib/components/settings/FormRow.svelte";
	import FormActions from "$lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import X from "$icon/x";

	let { data } = $props();

	const auth = getAuth();
	const apiUrl = $derived(page.data.publicConfig?.apiUrl as string | undefined);
	const repoDid = $derived(data.repo.repoDid);
	const back = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/settings/hooks`);

	let url = $state("");
	let secret = $state("");
	// canonical event ids -> selected; push is preselected, as in the design.
	let events = $state<Record<string, boolean>>(
		Object.fromEntries(WEBHOOK_EVENTS.map((e) => [e.id, e.id === "push"]))
	);

	const selected = $derived(WEBHOOK_EVENTS.filter((e) => events[e.id]).map((e) => e.id));
	const valid = $derived(url.trim().length > 0 && selected.length > 0);

	const create = createAction(async () => {
		const agent = auth.agent;
		const url_ = apiUrl;
		const did = repoDid;
		if (!agent || !url_ || !did) throw new Error("You must own this repository to add a webhook.");
		const ctx = createAppviewClient({ apiUrl: url_, agent });
		const trimmedSecret = secret.trim();
		await createWebhook(ctx, did, {
			url: url.trim(),
			events: selected,
			secret: trimmedSecret ? trimmedSecret : undefined
		});
		await goto(resolve(back as "/"));
	});
</script>

<DrillDown backLabel="Hooks" backHref={back} title="New webhook">
	{#if create.error}
		<ErrorAlert label={create.error} />
	{/if}

	<SettingsList padding="tight">
		<FormRow
			label="Payload URL"
			description="The URL that will receive the webhook POST requests."
			for="hook-url"
		>
			<Input id="hook-url" bind:value={url} placeholder="https://example.com/webhook" />
		</FormRow>

		<FormRow
			label="Secret"
			optional
			description="If provided, webhook payloads will be signed with HMAC-SHA256. Leave blank to send unsigned webhooks."
			for="hook-secret"
		>
			<Input id="hook-secret" bind:value={secret} placeholder="A secret for signed webhooks" />
		</FormRow>

		<FormRow
			label="Events"
			description="Additional event types (issues) will be available in future updates."
			align="start"
		>
			<div class="flex flex-col gap-1">
				{#each WEBHOOK_EVENTS as event (event.id)}
					<Checkbox bind:checked={events[event.id]}>{event.label}</Checkbox>
				{/each}
			</div>
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href={resolve(back as "/")} icon={X}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			loading={create.loading}
			disabled={!valid}
			onclick={create.run}
		>
			Add
		</Button>
	</FormActions>
</DrillDown>
