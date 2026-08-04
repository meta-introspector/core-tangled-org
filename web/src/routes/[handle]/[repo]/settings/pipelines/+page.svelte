<script lang="ts">
	import { resolve } from "$app/paths";
	import { getAuth } from "$lib/auth.svelte";
	import { createSpindleClient, listSecrets, removeSecret, type Secret } from "$lib/api/spindle";
	import { createLoad, createAction } from "$lib/action.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Skeleton from "$lib/components/ui/Skeleton.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import SettingsBlock from "$lib/components/settings/SettingsBlock.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import DocsButton from "$lib/components/settings/DocsButton.svelte";
	import Plus from "$icon/plus";
	import Trash from "$icon/trash-2";

	let { data } = $props();

	const auth = getAuth();
	const base = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/settings`);
	const path = (p: string) => resolve(p as "/");

	const spindleHost = $derived(data.repo.spindle);
	const repoUri = $derived(data.repo.uri);

	// spindle selection is stored on the repo record, not the spindle — changing
	// it is a pds write, out of scope here. show the configured spindle read-only.
	const spindleOptions = $derived(spindleHost ? [{ value: spindleHost }] : []);

	// secrets live on the spindle; load them if one is configured.
	const loaded = createLoad(async (): Promise<Secret[]> => {
		const agent = auth.agent;
		const host = spindleHost;
		const uri = repoUri;
		if (!agent || !host || !uri) return [];
		return listSecrets(createSpindleClient(host, agent), uri);
	});

	const remove = createAction(async (secret: Secret) => {
		const agent = auth.agent;
		const host = spindleHost;
		const uri = repoUri;
		if (!agent || !host || !uri) throw new Error("No spindle is configured for this repository.");
		await removeSecret(createSpindleClient(host, agent), uri, secret.key);
		loaded.update((list) => list.filter((s) => s.key !== secret.key));
	});

	const confirmRemove = (secret: Secret) => {
		if (remove.loading) return;
		if (!confirm(`Delete the secret ${secret.key}?`)) return;
		void remove.run(secret);
	};
</script>

<div class="flex min-h-8 w-full items-center gap-4">
	<h1 class="typography-heading-2 text-foreground-default">Pipelines</h1>
</div>

<SettingsBlock
	title="Spindle"
	description={[
		"Choose a spindle to execute your workflows on. Only repository owners can configure spindles.",
		"Spindles can be selfhosted."
	]}
	separator
>
	{#snippet action()}
		<DocsButton href="https://docs.tangled.org/spindles" />
	{/snippet}

	<SettingsList>
		<SettingsRow title="Spindle" stack>
			{#if spindleHost}
				<Select
					value={spindleHost}
					options={spindleOptions}
					label="Spindle"
					disabled
					class="w-full sm:w-80"
				/>
			{:else}
				<SettingsEmpty message="No spindle configured for this repository." />
			{/if}
		</SettingsRow>
	</SettingsList>
</SettingsBlock>

<SettingsBlock
	title="Secrets"
	description={[
		"Secrets are accessible in workflow runs via environment variables.",
		"Anyone with collaborator access to this repository can add and use secrets in workflow runs."
	]}
	separator
>
	{#snippet action()}
		<Button icon={Plus} href={path(`${base}/pipelines/secrets/new`)} disabled={!spindleHost}>
			Add secret
		</Button>
	{/snippet}

	{#if loaded.error}
		<ErrorAlert label={loaded.error} />
	{/if}
	{#if remove.error}
		<ErrorAlert label={remove.error} />
	{/if}

	{#if !spindleHost}
		<SettingsEmpty message="Configure a spindle to manage secrets." />
	{:else if loaded.loading}
		<SettingsList>
			{#each [0, 1] as row (row)}
				<div class="flex w-full items-center justify-between gap-4">
					<div class="flex flex-col gap-1.5">
						<Skeleton class="h-4 w-40 rounded-sm" />
						<Skeleton class="h-3 w-48 rounded-sm" />
					</div>
					<Skeleton class="h-8 w-20 shrink-0 rounded-sm" />
				</div>
			{/each}
		</SettingsList>
	{:else if (loaded.data?.length ?? 0) === 0}
		<SettingsEmpty message="No secrets yet" />
	{:else if loaded.data}
		<SettingsList>
			{#each loaded.data as secret (secret.key)}
				<SettingsRow stack>
					{#snippet label()}
						<span class="flex min-w-0 flex-col gap-1">
							<span class="typography-monospace-regular font-mono break-all text-foreground-default">
								{secret.key}
							</span>
							<span
								class="flex items-center gap-1.5 typography-paragraph-regular text-foreground-muted"
							>
								Added <TimeAgo value={secret.createdAt} variant="full" />
								<Avatar did={secret.createdBy} size="small" />
							</span>
						</span>
					{/snippet}
					<Button
						variant="danger"
						icon={Trash}
						loading={remove.loading && remove.args?.[0].key === secret.key}
						onclick={() => confirmRemove(secret)}
					>
						Delete
					</Button>
				</SettingsRow>
			{/each}
		</SettingsList>
	{/if}
</SettingsBlock>
