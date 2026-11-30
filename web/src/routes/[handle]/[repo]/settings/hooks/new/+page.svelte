<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import {
		createWebhook,
		isWebhookUrl,
		selectedWebhookEvents,
		WEBHOOK_EVENTS,
		webhookActivation,
		webhookEventSelection,
		webhookIsActive,
		type WebhookActivation,
		type WebhookEventSelection
	} from "#lib/api/webhooks.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Checkbox from "#lib/components/ui/Checkbox.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import Cross from "$icon/cross";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings/hooks`);
	const spindle = $derived(repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null);
	const target = $derived(spindleTargetOf(repo));

	type Secret = { kind: "none" } | { kind: "value"; value: string };
	type Draft = {
		url: string;
		secret: Secret;
		activation: WebhookActivation;
		events: WebhookEventSelection;
	};

	let draft = $state<Draft>({
		url: "",
		secret: { kind: "none" },
		activation: webhookActivation(true),
		events: webhookEventSelection()
	});

	const secretValue = () => (draft.secret.kind === "value" ? draft.secret.value : "");
	const setSecretValue = (value: string) => {
		draft.secret = value === "" ? { kind: "none" } : { kind: "value", value };
	};
	const selected = $derived(selectedWebhookEvents(draft.events));
	const valid = $derived(isWebhookUrl(draft.url) && selected.length > 0);

	const add = createAction(async () => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !valid) return;
		if (!spindle) throw new Error("Choose a spindle before adding a webhook.");
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		const secret = draft.secret.kind === "value" ? draft.secret.value.trim() : "";
		await createWebhook(agent, spindle, target, {
			url: draft.url.trim(),
			events: selected,
			active: webhookIsActive(draft.activation),
			...(secret ? { secret } : {})
		});
		await goto(resolve(back as "/"), { refreshAll: true });
	});
</script>

<DrillDown backLabel="Hooks" backHref={back} title="New webhook">
	<ErrorAlert label={add.error} />

	<SettingsList padding="small">
		<FormRow
			label="Payload URL"
			description="The URL that will receive the webhook POST requests."
			for="hook-url"
		>
			<Input
				id="hook-url"
				type="url"
				bind:value={draft.url}
				placeholder="https://example.com/webhook"
			/>
		</FormRow>

		<FormRow
			label="Secret"
			optional
			description="If provided, webhook payloads will be signed with HMAC-SHA256. Leave blank to send unsigned webhooks."
			for="hook-secret"
		>
			<Input
				id="hook-secret"
				type="password"
				autocomplete="new-password"
				bind:value={secretValue, setSecretValue}
				placeholder="A secret for signed webhooks"
			/>
		</FormRow>

		<FormRow
			label="Events"
			description="Additional event types (issues) will be available in future updates."
			align="start"
		>
			<div class="flex flex-col gap-2xs">
				{#each WEBHOOK_EVENTS as event (event.id)}
					<Checkbox bind:checked={draft.events[event.id]}>{event.label}</Checkbox>
				{/each}
			</div>
		</FormRow>

		<FormRow label="Active" description="Start delivering selected events immediately.">
			<Toggle
				bind:checked={
					() => webhookIsActive(draft.activation),
					(checked) => (draft.activation = webhookActivation(checked))
				}
				aria-label="Active"
			/>
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href={resolve(back as "/")} icon={Cross}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={!valid}
			loading={add.loading}
			onclick={add.run}>Add</Button
		>
	</FormActions>
</DrillDown>
