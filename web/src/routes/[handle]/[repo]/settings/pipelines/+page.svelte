<script lang="ts">
	import { refreshAll } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { getPreferences } from "#lib/api/preferences.ts";
	import { editManifest } from "#lib/api/repoSettings.ts";
	import { serviceDidForHost } from "#lib/auth/agent.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import { listSecrets, removeSecret, type Secret } from "#lib/api/secrets.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { guardUnsavedChanges } from "#lib/unsavedChanges.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import bonesLoadingprimitivesShortText from "#lib/bones/bones-loadingprimitives--short-text.bones.json";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "#lib/components/settings/SettingsSaveBar.svelte";
	import DocsButton from "#lib/components/settings/DocsButton.svelte";
	import Check from "$icon/check";
	import ChevronDown from "$icon/chevron-down";
	import Plus from "$icon/plus";
	import Trash from "$icon/trash-2";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const owner = $derived(data.access.canAdminister);
	const base = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);
	const path = (p: string) => resolve(p as "/");

	const NO_SPINDLE = "";
	const current = $derived(repo.spindle ?? repo.spindleNamed ?? NO_SPINDLE);
	let picked = $state<string>();
	const chosen = $derived(picked ?? current);
	const dirty = $derived(chosen !== current);
	guardUnsavedChanges(() => dirty);
	const reset = () => (picked = undefined);

	let confirming = $state(false);
	const requestSave = () => {
		if (current) confirming = true;
		else void save.run();
	};
	const confirmSave = async () => {
		await save.run();
		confirming = false;
	};

	const save = createAction(async () => {
		const agent = auth.agent;
		if (!agent) return;
		// the manifest names the spindle by did, the picker by host
		await editManifest(agent, data.publicConfig.bobbinUrl, repo, {
			spindle: chosen
				? chosen.startsWith("did:")
					? chosen
					: serviceDidForHost(chosen)
				: undefined
		});
		await refreshAll();
	});

	const spindles = createLoad(async (): Promise<string[]> => {
		const agent = auth.agent;
		if (!agent) return [];
		const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl, agent });
		return (await getPreferences(ctx)).spindles;
	});

	// spindle service auth needs the browser agent, so this cannot load in +page.ts
	const secrets = createLoad(async (): Promise<Secret[] | null> => {
		const agent = auth.agent;
		const spindle = repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null;
		const target = spindleTargetOf(repo);
		if (!agent || !spindle || !target) return null;
		return listSecrets(agent, spindle, target);
	});

	const drop = createAction(async (key: string) => {
		const agent = auth.agent;
		const spindle = repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null;
		const target = spindleTargetOf(repo);
		if (!agent || !spindle || !target) return;
		await removeSecret(agent, spindle, target, key);
		secrets.update((rows) => (rows ? rows.filter((row) => row.key !== key) : rows));
	});
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{/snippet}
	<SettingsHeader title="Pipelines">
		{#snippet action()}
			{#if owner}
				<SettingsSaveBar
					{dirty}
					saving={save.loading}
					onreset={reset}
					onsave={requestSave}
				/>
			{/if}
		{/snippet}
	</SettingsHeader>

	<ErrorAlert label={save.error ?? drop.error ?? secrets.error} />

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
				{#if owner}
					{@const options = [...new Set([current, ...(spindles.data ?? [])])].filter(
						Boolean
					)}
					<Dropdown
						variant="button"
						label="Spindle"
						class="w-full sm:w-80"
						triggerClass="w-full [&>span]:w-full"
						matchTriggerWidth
					>
						{#snippet trigger()}
							<span data-testid="chosenSpindle" class="min-w-0 truncate"
								>{chosen || "No spindle"}</span
							>
							<ChevronDown class="ml-auto size-3.5 shrink-0" aria-hidden="true" />
						{/snippet}
						{#each [NO_SPINDLE, ...options] as option (option)}
							<DropdownItem
								class="[&>span]:w-full [&>span]:justify-start"
								onclick={() => (picked = option)}
							>
								<span class="min-w-0 truncate">{option || "No spindle"}</span>
								{#if option === chosen}
									<Check class="ml-auto size-3.5 shrink-0" aria-hidden="true" />
								{/if}
							</DropdownItem>
						{/each}
					</Dropdown>
				{:else}
					<span class="typography-monospace-regular font-normal text-foreground-default">
						{current || "No spindle"}
					</span>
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
			<Button
				data-testid="addSecret"
				icon={Plus}
				disabled={!repo.spindle}
				href={path(`${base}/pipelines/secrets/new`)}>Add secret</Button
			>
		{/snippet}

		{#if !repo.spindle}
			<SettingsEmpty message="Choose a spindle to store secrets on" />
		{:else if secrets.loading}
			<SettingsList>
				{#each [0, 1] as _, i (i)}
					<SettingsRow stack>
						{#snippet label()}
							<div class="flex min-w-0 flex-col gap-1.5">
								<Bones capture={bonesLoadingprimitivesShortText} class="w-32" />
								<Bones capture={bonesLoadingprimitivesShortText} class="w-48" />
							</div>
						{/snippet}
					</SettingsRow>
				{/each}
			</SettingsList>
		{:else if secrets.error}
			<SettingsEmpty message="Couldn't reach {repo.spindle}" />
		{:else if (secrets.data ?? []).length === 0}
			<SettingsEmpty message="No secrets yet" />
		{:else}
			<SettingsList>
				{#each secrets.data ?? [] as secret (secret.key)}
					<SettingsRow stack>
						{#snippet label()}
							<span class="flex min-w-0 flex-col gap-2xs">
								<span
									data-testid="secretName"
									data-key={secret.key}
									class="typography-monospace-regular break-all text-foreground-default"
								>
									{secret.key}
								</span>
								<span
									class="flex items-center gap-1.5 typography-paragraph-regular text-foreground-muted"
								>
									Added <TimeAgo value={secret.createdAt} /> by
									<Avatar did={secret.createdBy} size="small" />
								</span>
							</span>
						{/snippet}
						<Button
							variant="destructive"
							icon={Trash}
							loading={drop.loading && drop.args?.[0] === secret.key}
							onclick={() => drop.run(secret.key)}>Delete</Button
						>
					</SettingsRow>
				{/each}
			</SettingsList>
		{/if}
	</SettingsBlock>
</Pending>

<ConfirmModal
	bind:open={confirming}
	title={chosen ? "Change spindle?" : "Remove spindle?"}
	description={`Existing CI statuses and logs for this repository will be lost. They live on ${current}${chosen ? ` and won't move to ${chosen}` : ""}.`}
	confirmLabel={chosen ? "Change spindle" : "Remove spindle"}
	loading={save.loading}
	onconfirm={confirmSave}
/>
