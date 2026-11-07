<script lang="ts">
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { deleteWebhook, listWebhooks, updateWebhook, type Webhook } from "#lib/api/webhooks.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import CodeChip from "#lib/components/settings/CodeChip.svelte";
	import Plus from "$icon/plus";
	import Eye from "$icon/eye";
	import Pencil from "$icon/pencil";
	import Trash from "$icon/trash-2";
	import Inbox from "$icon/inbox";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const base = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);
	const spindle = $derived(repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null);
	const target = $derived(spindleTargetOf(repo));
	const path = (value: string) => resolve(value as "/");

	const hooks = createLoad(async (): Promise<Webhook[] | null> => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !spindle) return null;
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		return listWebhooks(agent, spindle, target);
	});

	const setActive = (id: string, active: boolean) =>
		hooks.update(
			(rows) => rows?.map((hook) => (hook.id === id ? { ...hook, active } : hook)) ?? null
		);

	// the switch flips at once and flips back if the spindle refuses
	const toggle = createAction(async (id: string, active: boolean) => {
		setActive(id, active);
		try {
			const agent = await agentActingAs(auth.agent, data.actAs);
			if (!agent || !spindle || !target) throw new Error("Sign in to change this webhook.");
			await updateWebhook(agent, spindle, target, id, { active });
		} catch (cause) {
			setActive(id, !active);
			throw cause;
		}
	});

	const remove = createAction(async (id: string) => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !spindle || !target) return;
		await deleteWebhook(agent, spindle, target, id);
		hooks.update((rows) => rows?.filter((hook) => hook.id !== id) ?? null);
	});

	const confirmDelete = (hook: Webhook) => {
		if (confirm(`Delete the webhook for ${hook.url}?`)) void remove.run(hook.id);
	};
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{/snippet}

	<SettingsHeader title="Hooks" />

	<ErrorAlert label={hooks.error ?? toggle.error ?? remove.error} />

	<SettingsBlock
		description={[
			"Webhooks allow external services to be notified when certain events happen.",
			"When the specified events happen, we'll send a POST request to each of the URLs you provide."
		]}
	>
		{#snippet action()}
			<Button
				data-testid="newWebhook"
				icon={Plus}
				disabled={!spindle || !target}
				href={path(`${base}/hooks/new`)}>New webhook</Button
			>
		{/snippet}

		{#if !spindle}
			<SettingsEmpty message="Choose a spindle to configure webhooks" />
		{:else if hooks.loading}
			<Bones capture={settingsSettingspanelContentSkeletonFixture} />
		{:else if hooks.error}
			<SettingsEmpty message="Couldn't reach {repo.spindle}" />
		{:else if (hooks.data ?? []).length === 0}
			<SettingsEmpty message="No webhooks yet" />
		{:else}
			<SettingsList>
				{#each hooks.data ?? [] as hook (hook.id)}
					<div
						data-testid="webhookRow"
						data-url={hook.url}
						class="flex w-full flex-col gap-md sm:flex-row sm:items-start sm:justify-between"
					>
						<div class="flex min-w-0 flex-col gap-2xs">
							<CodeChip class="w-fit break-all">{hook.url}</CodeChip>
							<span
								class="flex items-center gap-1.5 typography-paragraph-regular text-foreground-muted"
							>
								<Eye class="size-3.5 shrink-0" aria-hidden="true" />
								{hook.events.join(", ")}
							</span>
							<span class="typography-paragraph-regular text-foreground-muted">
								Created <TimeAgo value={hook.createdAt} variant="full" />
							</span>
						</div>
						<div class="flex flex-col items-end gap-md sm:shrink-0">
							<Toggle
								data-testid="webhookSwitch"
								data-url={hook.url}
								checked={hook.active}
								disabled={toggle.loading && toggle.args?.[0] === hook.id}
								aria-label="Enable {hook.url}"
								onchange={(event) =>
									void toggle.run(hook.id, event.currentTarget.checked)}
							/>
							<div
								class="flex w-full items-center justify-between gap-xs sm:w-auto sm:justify-end"
							>
								<Button
									icon={Inbox}
									href={path(`${base}/hooks/${hook.id}/deliveries`)}
									>Deliveries</Button
								>
								<Button icon={Pencil} href={path(`${base}/hooks/${hook.id}`)}
									>Edit</Button
								>
								<Button
									variant="destructive"
									icon={Trash}
									loading={remove.loading && remove.args?.[0] === hook.id}
									onclick={() => confirmDelete(hook)}>Delete</Button
								>
							</div>
						</div>
					</div>
				{/each}
			</SettingsList>
		{/if}
	</SettingsBlock>
</Pending>
