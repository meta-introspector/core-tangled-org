<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { getAuth } from "$lib/auth.svelte";
	import { createAppviewClient } from "$lib/api/appview";
	import { listWebhooks, toggleWebhook, deleteWebhook, type Webhook } from "$lib/api/webhooks";
	import { createLoad, createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Toggle from "$lib/components/ui/Toggle.svelte";
	import Skeleton from "$lib/components/ui/Skeleton.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsBlock from "$lib/components/settings/SettingsBlock.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import CodeChip from "$lib/components/settings/CodeChip.svelte";
	import Plus from "$icon/plus";
	import Eye from "$icon/eye";
	import Trash from "$icon/trash-2";

	let { data } = $props();

	const auth = getAuth();
	const apiUrl = $derived(page.data.publicConfig?.apiUrl as string | undefined);
	const repoDid = $derived(data.repo.repoDid);
	const base = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/settings`);
	const path = (p: string) => resolve(p as "/");

	// resolves the authed appview client + repoDid, or throws if either is missing.
	const requireClient = () => {
		const agent = auth.agent;
		const url = apiUrl;
		const did = repoDid;
		if (!agent || !url || !did) throw new Error("You must own this repository to manage webhooks.");
		return { ctx: createAppviewClient({ apiUrl: url, agent }), did };
	};

	const loaded = createLoad(async (): Promise<Webhook[]> => {
		const agent = auth.agent;
		const url = apiUrl;
		const did = repoDid;
		if (!agent || !url || !did) return [];
		return listWebhooks(createAppviewClient({ apiUrl: url, agent }), did);
	});

	const toggle = createAction(async (hook: Webhook) => {
		const { ctx, did } = requireClient();
		const active = await toggleWebhook(ctx, did, hook.id);
		loaded.update((list) =>
			list.map((h) => (h.id === hook.id ? { ...h, active: active ?? !h.active } : h))
		);
	});

	const remove = createAction(async (hook: Webhook) => {
		const { ctx, did } = requireClient();
		await deleteWebhook(ctx, did, hook.id);
		loaded.update((list) => list.filter((h) => h.id !== hook.id));
	});

	const confirmRemove = (hook: Webhook) => {
		if (remove.loading) return;
		if (!confirm(`Delete the webhook for ${hook.url}?`)) return;
		void remove.run(hook);
	};

	const actionError = $derived(toggle.error ?? remove.error);
</script>

<div class="flex min-h-8 w-full items-center gap-4">
	<h1 class="typography-heading-2 text-foreground-default">Hooks</h1>
</div>

<SettingsBlock
	description={[
		"Webhooks allow external services to be notified when certain events happen.",
		"When the specified events happen, we'll send a POST request to each of the URLs you provide."
	]}
>
	{#snippet action()}
		<Button icon={Plus} href={path(`${base}/hooks/new`)}>New webhook</Button>
	{/snippet}

	{#if loaded.error}
		<ErrorAlert label={loaded.error} />
	{/if}
	{#if actionError}
		<ErrorAlert label={actionError} />
	{/if}

	{#if loaded.loading}
		<SettingsList>
			{#each Array.from({ length: 2 }) as _, i (i)}
				<div class="flex w-full flex-col gap-2">
					<Skeleton class="h-5 w-72 max-w-full rounded" />
					<Skeleton class="h-4 w-56 max-w-full rounded" />
					<Skeleton class="h-4 w-40 max-w-full rounded" />
				</div>
			{/each}
		</SettingsList>
	{:else if (loaded.data?.length ?? 0) === 0}
		<SettingsEmpty message="No webhooks yet" />
	{:else if loaded.data}
		<SettingsList>
			{#each loaded.data as hook (hook.id)}
				<!-- the toggle rides the top-right corner while the actions sit under it,
				     so this row is a two-column block rather than a SettingsRow. On a
				     phone the two columns stack and the actions spread across the width. -->
				<div class="flex w-full flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
					<div class="flex min-w-0 flex-col gap-1">
						<CodeChip class="w-fit break-all">{hook.url}</CodeChip>
						<span
							class="flex items-center gap-1.5 typography-paragraph-regular text-foreground-muted"
						>
							<Eye class="size-3.5 shrink-0" aria-hidden="true" />
							{hook.events.join(", ")}
						</span>
						<span class="typography-paragraph-regular text-foreground-muted">
							Added <TimeAgo value={hook.createdAt} variant="full" />
						</span>
					</div>
					<div class="flex flex-col items-end gap-4 sm:shrink-0">
						<Toggle
							checked={hook.active}
							disabled={toggle.loading}
							onchange={() => toggle.run(hook)}
							aria-label="Enable {hook.url}"
						/>
						<div class="flex w-full items-center justify-end gap-2 sm:w-auto">
							<Button
								variant="danger"
								icon={Trash}
								loading={remove.loading && remove.args?.[0].id === hook.id}
								onclick={() => confirmRemove(hook)}
							>
								Delete
							</Button>
						</div>
					</div>
				</div>
			{/each}
		</SettingsList>
	{/if}
</SettingsBlock>
