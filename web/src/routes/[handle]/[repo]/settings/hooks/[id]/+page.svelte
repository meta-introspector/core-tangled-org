<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import {
		isWebhookUrl,
		listWebhooks,
		selectedWebhookEvents,
		updateWebhook,
		WEBHOOK_EVENTS,
		webhookActivation,
		webhookEventSelection,
		webhookIsActive,
		type Webhook,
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
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Save from "$icon/save";
	import X from "$icon/x";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings/hooks`);
	const spindle = $derived(repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null);
	const target = $derived(spindleTargetOf(repo));

	const webhook = createLoad(async (): Promise<Webhook> => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent) throw new Error("Sign in to edit this webhook.");
		if (!spindle) throw new Error("This repository has no spindle configured.");
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		const hooks = await listWebhooks(agent, spindle, target);
		const found = hooks.find((hook) => hook.id === data.id);
		if (!found) throw new Error("Webhook not found.");
		return found;
	});

	type SecretChange = { kind: "keep" } | { kind: "replace"; value: string } | { kind: "remove" };
	type Editor =
		| { kind: "loading" }
		| {
				kind: "editing";
				id: string;
				url: string;
				secret: SecretChange;
				activation: WebhookActivation;
				events: WebhookEventSelection;
		  };

	let editor = $state<Editor>({ kind: "loading" });

	$effect(() => {
		const current = webhook.data;
		if (!current || (editor.kind === "editing" && current.id === editor.id)) return;
		editor = {
			kind: "editing",
			id: current.id,
			url: current.url,
			secret: { kind: "keep" },
			activation: webhookActivation(current.active),
			events: webhookEventSelection(current.events)
		};
	});

	const selected = $derived(
		editor.kind === "editing" ? selectedWebhookEvents(editor.events) : []
	);
	const valid = $derived(
		editor.kind === "editing" && isWebhookUrl(editor.url) && selected.length > 0
	);
	const secretValue = () =>
		editor.kind === "editing" && editor.secret.kind === "replace" ? editor.secret.value : "";
	const setSecretValue = (value: string) => {
		if (editor.kind !== "editing") return;
		editor.secret = value === "" ? { kind: "keep" } : { kind: "replace", value };
	};
	const removesSecret = () => editor.kind === "editing" && editor.secret.kind === "remove";
	const setRemovesSecret = (remove: boolean) => {
		if (editor.kind !== "editing") return;
		editor.secret = remove ? { kind: "remove" } : { kind: "keep" };
	};
	const isActive = () => editor.kind === "editing" && webhookIsActive(editor.activation);
	const setActive = (active: boolean) => {
		if (editor.kind !== "editing") return;
		editor.activation = webhookActivation(active);
	};

	const save = createAction(async () => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !valid || editor.kind !== "editing") return;
		if (!spindle) throw new Error("This repository has no spindle configured.");
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		const secret =
			editor.secret.kind === "remove"
				? { secret: "" }
				: editor.secret.kind === "replace" && editor.secret.value.trim()
					? { secret: editor.secret.value.trim() }
					: {};
		await updateWebhook(agent, spindle, target, editor.id, {
			url: editor.url.trim(),
			events: selected,
			active: webhookIsActive(editor.activation),
			...secret
		});
		await goto(resolve(back as "/"), { refreshAll: true });
	});
</script>

<DrillDown backLabel="Hooks" backHref={back} title="Edit webhook">
	<ErrorAlert label={webhook.error ?? save.error} />

	<!-- a reload keeps the form and its edits on screen; only the first load shows bones -->
	{#if webhook.loading && editor.kind === "loading"}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{:else if webhook.error}
		<SettingsEmpty message="Couldn't load this webhook" />
	{:else if editor.kind === "editing"}
		<SettingsList padding="small">
			<FormRow
				label="Payload URL"
				description="The URL that will receive the webhook POST requests."
				for="hook-url"
			>
				<Input id="hook-url" type="url" bind:value={editor.url} />
			</FormRow>

			<FormRow
				label="New secret"
				optional
				description="Leave blank to keep the existing secret."
				for="hook-secret"
			>
				<div class="flex flex-col gap-2">
					<Input
						id="hook-secret"
						type="password"
						autocomplete="new-password"
						bind:value={secretValue, setSecretValue}
						disabled={editor.secret.kind === "remove"}
						placeholder="A replacement secret"
					/>
					<Checkbox bind:checked={removesSecret, setRemovesSecret}
						>Remove the existing secret</Checkbox
					>
				</div>
			</FormRow>

			<FormRow
				label="Events"
				description="Additional event types (issues) will be available in future updates."
				align="start"
			>
				<div class="flex flex-col gap-1">
					{#each WEBHOOK_EVENTS as event (event.id)}
						<Checkbox bind:checked={editor.events[event.id]}>{event.label}</Checkbox>
					{/each}
				</div>
			</FormRow>

			<FormRow label="Active" description="Deliver selected events to this URL.">
				<Toggle bind:checked={isActive, setActive} aria-label="Active" />
			</FormRow>
		</SettingsList>

		<FormActions>
			<Button href={resolve(back as "/")} icon={X}>Cancel</Button>
			<Button
				variant="primary"
				icon={Save}
				disabled={!valid}
				loading={save.loading}
				onclick={save.run}>Save</Button
			>
		</FormActions>
	{/if}
</DrillDown>
