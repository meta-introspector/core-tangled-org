<script lang="ts">
	import { goto, invalidateAll } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { SvelteSet } from "svelte/reactivity";
	import { createAction } from "$lib/action.svelte";
	import {
		deleteRepoLabel,
		isBasicLabel,
		type LabelDefinition,
		type LabelView
	} from "$lib/api/labels";
	import type { RecordView, RepoRecord } from "$lib/api/records";
	import { deleteRepo, saveRepoRecord, setDefaultBranch } from "$lib/api/repoSettings";
	import { getAuth } from "$lib/auth.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";
	import Button from "$lib/components/ui/Button.svelte";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import type { InputTag } from "$lib/components/ui/inputField";
	import Modal from "$lib/components/ui/Modal.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import Toggle from "$lib/components/ui/Toggle.svelte";
	import SettingsBlock from "$lib/components/settings/SettingsBlock.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "$lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "$lib/components/settings/SettingsSaveBar.svelte";
	import SettingsSection from "$lib/components/settings/SettingsSection.svelte";
	import Plus from "$icon/plus";
	import X from "$icon/x";
	import Pencil from "$icon/pencil";
	import Trash from "$icon/trash-2";

	interface Props {
		repo: RepoInfo;
		record: RecordView<RepoRecord>;
		defaultBranch: string;
		branches: string[];
		labels: { defaults: LabelView[]; custom: LabelView[] };
		owner: boolean;
		bobbinUrl: string;
	}

	let { repo, record, defaultBranch, branches, labels, owner, bobbinUrl }: Props = $props();

	const auth = getAuth();
	const base = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);
	const path = (p: string) => resolve(p as "/");

	const saved = $derived({
		description: record.value.description ?? "",
		website: record.value.website ?? "",
		topics: record.value.topics ?? [],
		labels: record.value.labels ?? [],
		defaultBranch
	});

	const draft = () => ({
		description: saved.description,
		website: saved.website,
		topics: saved.topics.map((value): InputTag => ({ value })),
		labels: new SvelteSet<string>(saved.labels),
		defaultBranch: saved.defaultBranch
	});

	let form = $state(draft());
	const reset = () => (form = draft());

	const topicList = $derived(form.topics.map((tag) => tag.value));
	const sameList = (a: readonly string[], b: readonly string[]) =>
		a.length === b.length && a.every((value, index) => value === b[index]);
	const labelsChanged = $derived(
		form.labels.size !== saved.labels.length ||
			saved.labels.some((uri) => !form.labels.has(uri))
	);
	const recordChanged = $derived(
		form.description !== saved.description ||
			form.website !== saved.website ||
			!sameList(topicList, saved.topics) ||
			labelsChanged
	);
	const branchChanged = $derived(form.defaultBranch !== saved.defaultBranch);
	const dirty = $derived(recordChanged || branchChanged);

	const branchOptions = $derived(
		branches.length > 0 ? branches : [saved.defaultBranch].filter(Boolean)
	);

	const labelMeta = (label: LabelDefinition): string => {
		const basic = isBasicLabel(label);
		return [
			basic ? "Basic" : `${label.valueType.type} type`,
			...(basic ? [] : [`${label.valueType.format} format`]),
			...(label.multiple ? ["Multiple"] : []),
			label.scope.join(", ")
		].join(" · ");
	};

	const subscribe = (uri: string, on: boolean) => {
		if (on) form.labels.add(uri);
		else form.labels.delete(uri);
	};

	const save = createAction(async () => {
		const agent = auth.agent;
		if (!agent) return;
		try {
			if (recordChanged) {
				await saveRepoRecord(agent, bobbinUrl, record, {
					description: form.description.trim() || undefined,
					website: form.website.trim() || undefined,
					topics: topicList,
					labels: [...form.labels]
				});
			}
			if (branchChanged) {
				if (!repo.repoDid) throw new Error("This repository has no DID on its knot yet.");
				await setDefaultBranch(agent, repo.knot, repo.repoDid, form.defaultBranch);
			}
		} finally {
			await invalidateAll();
		}
	});

	let labelPendingDelete = $state<LabelView | null>(null);
	let labelDeleteOpen = $state(false);
	const confirmLabelDelete = (label: LabelView) => {
		labelPendingDelete = label;
		labelDeleteOpen = true;
	};
	const removeLabel = createAction(async (label: LabelView) => {
		const agent = auth.agent;
		if (!agent) return;
		try {
			await deleteRepoLabel(agent, bobbinUrl, record, label.uri);
			form.labels.delete(label.uri);
		} finally {
			await invalidateAll();
		}
	});
	const removePendingLabel = async () => {
		if (!labelPendingDelete) return;
		await removeLabel.run(labelPendingDelete);
		if (!removeLabel.error) labelDeleteOpen = false;
	};

	let confirmDelete = $state(false);
	let confirmName = $state("");
	const destroy = createAction(async () => {
		const agent = auth.agent;
		if (!agent) return;
		await deleteRepo(agent, bobbinUrl, { ...repo, cid: record.cid });
		confirmDelete = false;
		await goto(resolve(`/${repo.ownerHandle}` as "/"), { invalidateAll: true });
	});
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
				<SettingsRow title="Topics" description="List of topics separated by spaces." stack>
					<Input
						rich
						bind:tags={form.topics}
						commitOn={["space", "enter"]}
						label="Topics"
						placeholder="Add a topic"
						class="w-full sm:w-80"
					/>
				</SettingsRow>
			</SettingsList>
		{/if}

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
	</div>

	{#if owner}
		<SettingsSection id="labels" title="Labels" framed={false} headingGap="4">
			<div class="flex w-full flex-col gap-md">
				<SettingsBlock
					title="Default labels"
					titleSize="large"
					description={[
						"Manage your issues and pulls by creating labels to categorize them. Only repository owners may configure labels.",
						"You may choose to subscribe to default labels, or create entirely custom labels."
					]}
				>
					{#snippet action()}
						<Button
							icon={X}
							onclick={() =>
								labels.defaults.forEach((l) => form.labels.delete(l.uri))}
						>
							Unsubscribe all
						</Button>
					{/snippet}

					{#if labels.defaults.length === 0}
						<SettingsEmpty message="No default labels published" />
					{:else}
						<SettingsList>
							{#each labels.defaults as item (item.uri)}
								<SettingsRow>
									{#snippet label()}
										<span class="flex min-w-0 flex-col gap-2xs">
											<span class="flex items-center gap-xs">
												<span
													class="size-2 shrink-0 rounded-full"
													style="background-color: {item.value.color ??
														'#6b7280'}"
													aria-hidden="true"
												></span>
												<span
													class="typography-paragraph-regular text-foreground-default"
												>
													{item.value.name}
												</span>
											</span>
											<span
												class="typography-paragraph-regular text-foreground-muted"
											>
												{labelMeta(item.value)}
											</span>
										</span>
									{/snippet}
									<Toggle
										checked={form.labels.has(item.uri)}
										onchange={(event) =>
											subscribe(item.uri, event.currentTarget.checked)}
										aria-label={item.value.name}
									/>
								</SettingsRow>
							{/each}
						</SettingsList>
					{/if}
				</SettingsBlock>

				<SettingsBlock title="Custom labels" titleSize="large">
					{#snippet action()}
						<Button icon={Plus} href={path(`${base}/labels/new`)}
							>Add custom label</Button
						>
					{/snippet}
					<ErrorAlert label={removeLabel.error} />
					{#if labels.custom.length === 0}
						<SettingsEmpty message="No custom labels added yet" />
					{:else}
						<SettingsList>
							{#each labels.custom as item (item.uri)}
								<SettingsRow
									title={item.value.name}
									description={labelMeta(item.value)}
								>
									<Button
										variant="ghost"
										size="small"
										icon={Trash}
										loading={removeLabel.loading &&
											removeLabel.args?.[0].uri === item.uri}
										onclick={() => confirmLabelDelete(item)}
										aria-label="Delete {item.value.name}"
									/>
									<Toggle
										checked={form.labels.has(item.uri)}
										onchange={(event) =>
											subscribe(item.uri, event.currentTarget.checked)}
										aria-label={item.value.name}
									/>
								</SettingsRow>
							{/each}
						</SettingsList>
					{/if}
				</SettingsBlock>
			</div>
		</SettingsSection>

		<Separator />

		<SettingsSection title="Danger zone" headingGap="4">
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

<div class="flex w-full justify-end">
	<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={save.run} />
</div>

<ConfirmModal
	bind:open={labelDeleteOpen}
	title="Delete label?"
	description={labelPendingDelete
		? `Are you sure you want to delete the label ${labelPendingDelete.value.name}? It will be removed from every repository that uses it.`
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
	<Input bind:value={confirmName} placeholder={repo.name} />
	{#snippet footer()}
		<Button icon={X} onclick={() => (confirmDelete = false)}>Cancel</Button>
		<Button
			variant="danger"
			icon={Trash}
			disabled={confirmName.trim() !== repo.name}
			loading={destroy.loading}
			onclick={destroy.run}
		>
			Delete repository
		</Button>
	{/snippet}
</Modal>
