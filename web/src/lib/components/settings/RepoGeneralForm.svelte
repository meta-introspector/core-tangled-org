<script lang="ts">
	import { goto, refreshAll } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import type { Did } from "@atcute/lexicons/syntax";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { deleteRepoLabel, type LabelView } from "#lib/api/labels.ts";
	import { setRepositoryPinned } from "#lib/api/pinning.ts";
	import { ifPublic } from "#lib/api/public.ts";
	import { loadProfile } from "#lib/api/profileSettings.ts";
	import { cobTarget } from "#lib/api/repo.ts";
	import type { RecordView, RepoRecord } from "#lib/api/records.ts";
	import { deleteRepo, editManifest, setDefaultBranch } from "#lib/api/repoSettings.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { guardUnsavedChanges } from "#lib/unsavedChanges.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ColorBall from "#lib/components/ui/ColorBall.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import type { InputTag } from "#lib/components/ui/inputField.ts";
	import Modal from "#lib/components/ui/Modal.svelte";
	import Select from "#lib/components/ui/Select.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import PublishRepo from "#lib/components/settings/PublishRepo.svelte";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "#lib/components/settings/SettingsSaveBar.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";
	import Plus from "$icon/plus";
	import Cross from "$icon/cross";
	import Pencil from "$icon/pencil";
	import Trash from "$icon/trash";

	interface Props {
		repo: RepoInfo;
		record: RecordView<RepoRecord>;
		branches: string[];
		labels: LabelView[];
		owner: boolean;
		bobbinUrl: string;
		actAs?: Did | null;
		privateReposPreview?: boolean;
		delegationDid: string;
	}

	let {
		repo,
		record,
		branches,
		labels,
		owner,
		bobbinUrl,
		actAs,
		privateReposPreview,
		delegationDid
	}: Props = $props();

	const auth = getAuth();
	const base = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);
	const path = (p: string) => resolve(p as "/");

	const saved = $derived({
		description: record.value.description ?? "",
		website: record.value.website ?? "",
		topics: record.value.topics ?? [],
		defaultBranch: repo.git?.defaultBranch ?? ""
	});

	const draft = () => ({
		description: saved.description,
		website: saved.website,
		topics: saved.topics.map((value): InputTag => ({ value })),
		defaultBranch: saved.defaultBranch
	});

	let form = $state(draft());
	let pinDraft = $state<boolean | null>(null);
	const reset = () => {
		form = draft();
		pinDraft = null;
	};

	const topicList = $derived(form.topics.map((tag) => tag.value));
	const sameList = (a: readonly string[], b: readonly string[]) =>
		a.length === b.length && a.every((value, index) => value === b[index]);
	const manifestDirty = $derived(
		form.description !== saved.description ||
			form.website !== saved.website ||
			!sameList(topicList, saved.topics)
	);
	const branchDirty = $derived(form.defaultBranch !== saved.defaultBranch);

	const pinKey = $derived(repo.repoDid ?? repo.uri);
	const pin = $derived(ifPublic({ key: pinKey, private: repo.private }));
	const ownerProfile = createLoad(() =>
		loadProfile(createBobbinClient({ serviceUrl: bobbinUrl }), repo.ownerDid)
	);
	const pinned = $derived(
		(ownerProfile.data?.pinnedRepositories ?? []).some((key) => key === pinKey)
	);
	const pinDirty = $derived(pinDraft !== null && pinDraft !== pinned);
	const dirty = $derived(manifestDirty || branchDirty || pinDirty);

	const branchOptions = $derived(
		branches.length > 0 ? branches : [saved.defaultBranch].filter(Boolean)
	);

	const save = createAction(async () => {
		const agent = await agentActingAs(auth.agent, actAs);
		if (!agent) return;
		try {
			if (manifestDirty) {
				await editManifest(agent, bobbinUrl, repo, {
					description: form.description.trim() || undefined,
					website: form.website.trim() || undefined,
					topics: topicList
				});
			}
			if (branchDirty && form.defaultBranch) {
				if (!repo.repoDid) throw new Error("This repository has no DID on its knot yet.");
				await setDefaultBranch(
					agent,
					bobbinUrl,
					repo.knot,
					repo.repoDid,
					form.defaultBranch
				);
			}
			if (pin && pinDirty && pinDraft !== null) {
				const record = await setRepositoryPinned(
					createBobbinClient({ serviceUrl: bobbinUrl }),
					agent,
					repo.ownerDid as Did,
					pin,
					pinDraft
				);
				ownerProfile.update(() => record);
				pinDraft = null;
			}
		} finally {
			await refreshAll();
		}
	});

	let labelPendingDelete = $state<LabelView | null>(null);
	let labelDeleteOpen = $state(false);
	const confirmLabelDelete = (label: LabelView) => {
		labelPendingDelete = label;
		labelDeleteOpen = true;
	};
	const removeLabel = createAction(async (label: LabelView) => {
		const agent = await agentActingAs(auth.agent, actAs);
		if (!agent) return;
		try {
			await deleteRepoLabel(agent, cobTarget(repo), bobbinUrl, label.uri);
		} finally {
			await refreshAll();
		}
	});
	const removePendingLabel = async () => {
		if (!labelPendingDelete) return;
		await removeLabel.run(labelPendingDelete);
		if (!removeLabel.error) labelDeleteOpen = false;
	};

	let confirmDelete = $state(false);
	let confirmName = $state("");
	$effect(() => {
		if (!confirmDelete) confirmName = "";
	});
	const destroy = createAction(async () => {
		const agent = await agentActingAs(auth.agent, actAs);
		if (!agent) return;
		await deleteRepo(agent, bobbinUrl, repo);
		confirmDelete = false;
		await goto(resolve(`/${repo.ownerHandle}` as "/"), { refreshAll: true });
	});
	guardUnsavedChanges(() => dirty && !destroy.loading);
</script>

<SettingsHeader title="General">
	{#snippet action()}
		<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={save.run} />
	{/snippet}
</SettingsHeader>

<ErrorAlert label={save.error} />

<div class="flex w-full flex-col gap-3xl">
	<div class="flex w-full flex-col gap-md">
		{#if owner}
			<SettingsList>
				<SettingsRow title="Description" stack>
					<Input
						bind:value={form.description}
						placeholder="What this project is about"
						class="w-full sm:w-80"
					/>
				</SettingsRow>
				<SettingsRow title="Website" stack>
					<Input bind:value={form.website} placeholder="URL" class="w-full sm:w-80" />
				</SettingsRow>
				<SettingsRow
					title="Topics"
					description="List of topics separated by spaces or commas."
					stack
				>
					<Input
						rich
						bind:tags={form.topics}
						commitOn={["space", "comma", "enter"]}
						label="Topics"
						placeholder="Add a topic"
						class="w-full sm:w-80"
					/>
				</SettingsRow>
				{#if pin}
					<SettingsRow
						title="Pin to profile"
						description="Show this repository in the pinned repositories on @{repo.ownerHandle}."
						stack
					>
						<div class="flex flex-col items-end gap-xs">
							<Toggle
								checked={pinDraft ?? pinned}
								disabled={(!ownerProfile.data && ownerProfile.loading) ||
									save.loading}
								aria-label="Pin to profile"
								onchange={(event) => (pinDraft = event.currentTarget.checked)}
							/>
							<ErrorAlert label={ownerProfile.error} />
						</div>
					</SettingsRow>
				{/if}
			</SettingsList>
		{/if}

		{#if repo.git}
			<SettingsList>
				<SettingsRow
					title="Default branch"
					description={[
						'The default branch is considered the "base" branch in your repository, against which all pull requests and code commits are automatically made, unless you specify a different branch.'
					]}
					stack
				>
					<Select
						rich
						bind:value={form.defaultBranch}
						options={branchOptions.map((branch) => ({ value: branch }))}
						label="Default branch"
						searchPlaceholder="Find a branch…"
						emptyLabel="No branch matches"
						class="w-full sm:w-80"
					/>
				</SettingsRow>
			</SettingsList>
		{/if}
	</div>

	<SettingsSection id="labels" title="Labels" framed={false} headingGap="4">
		<div class="flex w-full flex-col gap-md">
			<SettingsBlock
				title="Labels"
				titleSize="large"
				description="Manage your issues and pulls by creating labels to categorize them. Owners and collaborators may configure labels."
			>
				{#snippet action()}
					<Button icon={Plus} href={path(`${base}/labels/new`)}>Add label</Button>
				{/snippet}
				<ErrorAlert label={removeLabel.error} />
				{#if labels.length === 0}
					<SettingsEmpty message="No labels added yet" />
				{:else}
					<SettingsList>
						{#each labels as item (item.uri)}
							<SettingsRow>
								{#snippet label()}
									<span class="flex min-w-0 items-center gap-xs">
										<ColorBall color={item.value.color ?? ""} size="small" />
										<span
											data-testid="settingsRowTitle"
											class="min-w-0 typography-paragraph-regular wrap-anywhere text-foreground-default"
											>{item.value.name}</span
										>
									</span>
								{/snippet}
								<Button
									data-name={item.value.name}
									variant="ghost"
									size="small"
									icon={Trash}
									loading={removeLabel.loading &&
										removeLabel.args?.[0].uri === item.uri}
									onclick={() => confirmLabelDelete(item)}
									aria-label="Delete {item.value.name}"
								/>
							</SettingsRow>
						{/each}
					</SettingsList>
				{/if}
			</SettingsBlock>
		</div>
	</SettingsSection>

	{#if owner}
		<Separator />

		<SettingsSection name="danger" title="Danger zone" headingGap="4">
			{#if privateReposPreview && repo.private}
				<PublishRepo {repo} {bobbinUrl} {delegationDid} />
			{/if}
			<SettingsRow title="Rename">
				<Button icon={Pencil} href={path(`${base}/rename`)}>Rename repository</Button>
			</SettingsRow>
			<SettingsRow
				title="Delete"
				description="Deleting a repository is irreversible and permanent. Be certain before deleting a repository."
				stack
			>
				<Button variant="danger" icon={Trash} onclick={() => (confirmDelete = true)}>
					Delete repository
				</Button>
			</SettingsRow>
		</SettingsSection>
	{/if}
</div>

<div class="flex w-full flex-wrap justify-end gap-md">
	<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={save.run} />
</div>

<ConfirmModal
	bind:open={labelDeleteOpen}
	title="Delete label?"
	description={labelPendingDelete
		? `Are you sure you want to delete the label ${labelPendingDelete.value.name}? It will be removed from every issue and pull request.`
		: undefined}
	confirmLabel="Delete"
	loading={removeLabel.loading}
	onconfirm={removePendingLabel}
/>

<Modal
	bind:open={confirmDelete}
	title="Delete {repo.name}?"
	description="This removes the repository from {repo.knot} and deletes its record. Type the repository name to confirm."
>
	<ErrorAlert label={destroy.error} />
	<Input bind:value={confirmName} placeholder={repo.name} autocomplete="off" />
	{#snippet footer()}
		<Button icon={Cross} onclick={() => (confirmDelete = false)}>Cancel</Button>
		<Button
			variant="destructive"
			icon={Trash}
			disabled={confirmName.trim() !== repo.name}
			loading={destroy.loading}
			onclick={destroy.run}
		>
			Delete repository
		</Button>
	{/snippet}
</Modal>
