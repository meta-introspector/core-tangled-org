<script lang="ts">
	import { refreshAll } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { serviceUrlFor, tryHostForKnot } from "#lib/api/_request.ts";
	import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
	import { editSavedServices, getPreferences } from "#lib/api/preferences.ts";
	import { declareRepo } from "#lib/api/pipelineActions.ts";
	import { editManifest } from "#lib/api/repoSettings.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import { serviceDidForHost } from "#lib/auth/agent.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import { listSecrets, removeSecret, type Secret } from "#lib/api/secrets.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import ServicePicker, {
		OTHER_SERVICE,
		chosenHost
	} from "#lib/components/repo/ServicePicker.svelte";
	import { guardUnsavedChanges } from "#lib/unsavedChanges.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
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
	let choice = $derived(current);
	let address = $state("");
	let remember = $state(true);
	const chosen = $derived(
		chosenHost(choice, address) || (choice === OTHER_SERVICE ? current : "")
	);
	const dirty = $derived(chosen !== current);
	const addressError = $derived(
		repo.spindleNamed && !repo.spindle
			? "This spindle has no web address. Choose a spindle by hostname instead."
			: undefined
	);
	guardUnsavedChanges(() => dirty);
	const reset = () => {
		choice = current;
		address = "";
		remember = true;
	};

	let confirming = $state(false);
	const requestSave = () => {
		if (current) confirming = true;
		else void save.run();
	};
	const confirmSave = async () => {
		await save.run();
		confirming = false;
	};

	// save is disabled once the picker is clean, a failed declare needs its own retry
	const declare = createAction(async () => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !repo.spindle || !repo.repoDid) return;
		await declareRepo(agent, new URL(serviceUrlFor(repo.spindle)), didOf(repo.repoDid));
		return true;
	});

	const declareError = $derived.by(() => {
		const failed = page.state.spindleDeclarationError;
		if (declare.data || declare.loading) return undefined;
		return (
			declare.error ??
			(failed && failed.repoDid === repo.repoDid
				? `The repository was created, but its spindle couldn't be set up: ${failed.message}`
				: undefined)
		);
	});

	const save = createAction(async () => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent) return;
		const host = tryHostForKnot(chosen);
		if (host && choice === OTHER_SERVICE && remember && address.trim()) {
			const ctx = createAuthenticatedBobbinClient(data.publicConfig, agent);
			await editSavedServices(ctx, "spindles", (hosts) =>
				hosts.includes(host) ? hosts : [...hosts, host]
			);
		}
		// the manifest names the spindle by did, the picker by host
		await editManifest(agent, data.publicConfig.bobbinUrl, repo, {
			spindle: chosen
				? chosen.startsWith("did:")
					? chosen
					: serviceDidForHost(chosen)
				: undefined
		});
		await refreshAll();
		reset();
		if (repo.private) await declare.run();
	});

	const official = $derived(data.publicConfig.primarySpindleHostname);
	const spindleList = (saved: string[]): string[] => [
		...new Set([official, current, ...saved].filter(Boolean))
	];
	const hosts = $derived.by(() => {
		const agent = auth.agent;
		if (!agent) return Promise.resolve(spindleList([]));
		const ctx = createAuthenticatedBobbinClient(data.publicConfig, agent);
		return getPreferences(ctx)
			.then((saved) => spindleList(saved.spindles))
			.catch(() => spindleList([]));
	});

	const attaching = $derived((repo.private && save.loading) || declare.loading);
	// spindle service auth needs the browser agent, so this cannot load in +page.ts
	const secrets = createLoad(async (): Promise<Secret[] | null> => {
		if (attaching) return null;
		const spindle = repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null;
		const target = spindleTargetOf(repo);
		if (!spindle || !target) return null;
		const agent = await agentActingAs(auth.agent, data.actAs);
		return agent ? listSecrets(agent, spindle, target) : null;
	});

	const drop = createAction(async (key: string) => {
		const agent = await agentActingAs(auth.agent, data.actAs);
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

	<ErrorAlert label={save.error ?? declareError ?? drop.error ?? secrets.error ?? addressError} />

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
			<SettingsRow title="Spindle" align="start" stack>
				{#if owner}
					<div class="w-full sm:w-80">
						<ServicePicker
							kind="spindle"
							{hosts}
							{official}
							none="No spindle"
							bind:choice
							bind:address
							bind:remember
						/>
					</div>
				{:else}
					<span class="typography-monospace-regular font-normal text-foreground-default">
						{current || "No spindle"}
					</span>
				{/if}
				{#if owner && (declareError || declare.loading)}
					<Button loading={declare.loading} onclick={() => declare.run()}
						>Try again</Button
					>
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
		{:else if attaching || secrets.loading}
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
			<Button onclick={secrets.run}>Try again</Button>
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
