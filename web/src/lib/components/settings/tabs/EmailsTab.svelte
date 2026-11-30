<script module lang="ts">
	import { SvelteMap } from "svelte/reactivity";
	import type { ListEmailItem } from "#lib/api/emails.ts";
	import type { Fetch } from "#lib/fetch.ts";

	const lastLoaded = new SvelteMap<string, ListEmailItem[]>();
</script>

<script lang="ts">
	import type { ResolvedPathname } from "$app/types";
	import { page } from "$app/state";
	import { SvelteSet } from "svelte/reactivity";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createDeliberiClient } from "#lib/api/deliberi.ts";
	import {
		listEmails,
		addEmail,
		deleteEmail,
		setPrimaryEmail,
		markPrimary,
		removeEmailRow,
		emailServiceError
	} from "#lib/api/emails.ts";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesShortText from "#lib/bones/bones-loadingprimitives--short-text.bones.json";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import Plus from "$icon/plus";
	import Trash from "$icon/trash";
	import Envelope from "$icon/envelope";
	import Star from "$icon/star";
	import Check from "$icon/check";
	import Reload from "$icon/reload";
	import StatusPending from "$icon/status-pending";
	import Send from "$icon/send";
	import Cross from "$icon/cross";
	import {
		hasUnverifiedEmails,
		recheckUnverifiedEmails
	} from "#lib/components/settings/tabs/emailRecheck.ts";

	interface Props {
		embedded?: boolean;
		addHref?: ResolvedPathname | null;
		inlineAdd?: boolean;
		pollUnverified?: boolean;
		initialEmails?: ListEmailItem[];
		deliberiUrl?: string;
		fetcher?: Fetch;
	}

	let {
		embedded = false,
		addHref = "/settings/emails/new" as ResolvedPathname,
		inlineAdd = false,
		pollUnverified = true,
		initialEmails,
		deliberiUrl: deliberiUrlProp,
		fetcher
	}: Props = $props();

	const auth = getAuth();
	const deliberiUrl = $derived(
		deliberiUrlProp ?? (page.data.publicConfig?.deliberiUrl as string | undefined)
	);

	const linkSent = new SvelteSet<string>();
	let addingEmail = $state(false);
	let newEmail = $state("");
	const validNewEmail = $derived(/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(newEmail.trim()));

	const fetchEmails = async (): Promise<ListEmailItem[] | null> => {
		const agent = auth.agent;
		const url = deliberiUrl;
		if (!agent || !url) return null;
		const ctx = createDeliberiClient({ deliberiUrl: url, agent, fetch: fetcher });
		return (await listEmails(ctx)).emails;
	};

	const load = createLoad(fetchEmails, emailServiceError);
	const cacheKey = $derived(`${deliberiUrl}|${auth.currentDid}`);
	const seed = $derived(initialEmails ?? lastLoaded.get(cacheKey));
	const emails = $derived(load.data ?? seed ?? []);
	$effect(() => {
		if (load.data) lastLoaded.set(cacheKey, load.data);
	});

	$effect(() => {
		if (!pollUnverified || !load.data || !hasUnverifiedEmails(load.data)) return;
		return recheckUnverifiedEmails(
			() => load.data ?? [],
			async () => {
				const rows = await fetchEmails();
				return rows ?? [];
			},
			(updated) => {
				load.update(() => updated);
			}
		);
	});

	const addOne = createAction(async (address: string) => {
		const agent = auth.agent;
		const url = deliberiUrl;
		if (!agent || !url) throw new Error("You need to be signed in to add an email address.");
		const ctx = createDeliberiClient({ deliberiUrl: url, agent, fetch: fetcher });
		await addEmail(ctx, address);
		newEmail = "";
		addingEmail = false;
		linkSent.add(address);
		const next = await fetchEmails();
		if (next) {
			load.update(() => next);
		}
	}, emailServiceError);

	const resendOne = createAction(async (address: string) => {
		const agent = auth.agent;
		const url = deliberiUrl;
		if (!agent || !url) return;
		const ctx = createDeliberiClient({ deliberiUrl: url, agent, fetch: fetcher });
		await addEmail(ctx, address);
		linkSent.add(address);
	}, emailServiceError);

	const setPrimaryOne = createAction(async (address: string) => {
		const agent = auth.agent;
		const url = deliberiUrl;
		if (!agent || !url) return;
		const ctx = createDeliberiClient({ deliberiUrl: url, agent, fetch: fetcher });
		await setPrimaryEmail(ctx, address);
		load.update((rows) => (rows ? markPrimary(rows, address) : rows));
	}, emailServiceError);

	const deleteOne = createAction(async (address: string) => {
		const agent = auth.agent;
		const url = deliberiUrl;
		if (!agent || !url) return;
		const ctx = createDeliberiClient({ deliberiUrl: url, agent, fetch: fetcher });
		await deleteEmail(ctx, address);
		load.update((rows) => (rows ? removeEmailRow(rows, address) : rows));
	}, emailServiceError);

	let deleteConfirmOpen = $state(false);
	let emailPendingDelete = $state<string | null>(null);

	const confirmDelete = (address: string) => {
		if (deleteOne.loading) return;
		emailPendingDelete = address;
		deleteConfirmOpen = true;
	};

	const removeSelected = async () => {
		if (!emailPendingDelete) return;
		await deleteOne.run(emailPendingDelete);
		if (!deleteOne.error) deleteConfirmOpen = false;
	};
</script>

{#if !embedded}
	<SettingsHeader
		title="Emails"
		description="Commits authored using emails listed here will be associated with your Tangled profile."
	/>
{/if}

<div class="flex w-full flex-col gap-md">
	{#if addHref}
		<SettingsToolbar>
			{#snippet end()}
				<Button href={addHref} icon={Plus}>Add email</Button>
			{/snippet}
		</SettingsToolbar>
	{:else if inlineAdd}
		<SettingsToolbar>
			{#snippet end()}
				{#if !addingEmail}
					<Button icon={Plus} onclick={() => (addingEmail = true)}>Add email</Button>
				{/if}
			{/snippet}
		</SettingsToolbar>

		{#if addingEmail}
			<form
				class="flex flex-col gap-3 rounded-md border border-border-default bg-background-subtle p-xs"
				onsubmit={(e) => {
					e.preventDefault();
					if (validNewEmail && !addOne.loading) {
						addOne.run(newEmail.trim());
					}
				}}
			>
				<div class="flex flex-col gap-2 sm:flex-row sm:items-center">
					<Input
						type="email"
						placeholder="you@example.com"
						bind:value={newEmail}
						class="flex-1"
						error={!!addOne.error}
					/>
					<div class="flex items-center gap-2">
						<Button
							variant="ghost"
							icon={Cross}
							disabled={addOne.loading}
							onclick={() => {
								addingEmail = false;
								newEmail = "";
							}}
						>
							Cancel
						</Button>
						<Button
							type="submit"
							icon={Send}
							disabled={!validNewEmail || addOne.loading}
							loading={addOne.loading}
						>
							Send verification
						</Button>
					</div>
				</div>
				<ErrorAlert label={addOne.error} />
			</form>
		{/if}
	{/if}

	<ErrorAlert label={load.error} />

	{#if load.loading && !seed}
		<SettingsList>
			{#each [0, 1, 2] as _, i (i)}
				<div class="flex w-full items-center justify-between gap-md">
					<div class="flex min-w-0 flex-col gap-1.5">
						<Bones capture={bonesLoadingprimitivesShortText} class="w-48" />
						<Bones capture={bonesLoadingprimitivesShortText} class="w-24" />
					</div>
					<div class="flex shrink-0 items-center gap-xs">
						<Bones capture={bonesLoadingprimitivesShortText} class="w-20" />
						<Bones capture={bonesLoadingprimitivesShortText} class="w-8" />
					</div>
				</div>
			{/each}
		</SettingsList>
	{:else if !load.error && emails.length === 0}
		<SettingsEmpty message="No emails added yet" />
	{:else if !load.error}
		<SettingsList>
			{#each emails as email (email.address)}
				<SettingsRow icon={Envelope} title={email.address} stack>
					{#snippet tags()}
						{#if email.verified}
							<Tag color="success" icon={Check}>Verified</Tag>
						{:else}
							<Tag color="warning" icon={StatusPending}>Unverified</Tag>
						{/if}
						{#if email.primary}
							<Tag color="info" icon={Star}>Primary</Tag>
						{/if}
					{/snippet}
					{#snippet meta()}
						<span class="typography-paragraph-regular text-foreground-muted">
							{#if !email.verified && linkSent.has(email.address)}
								verification link sent, check your inbox
							{:else}
								added <TimeAgo value={email.createdAt} variant="full" />
							{/if}
						</span>
					{/snippet}
					{#if email.verified && !email.primary}
						<Button
							icon={Star}
							disabled={setPrimaryOne.loading}
							onclick={() => setPrimaryOne.run(email.address)}
						>
							Set as primary
						</Button>
					{/if}
					{#if !email.verified}
						<Button
							icon={Reload}
							disabled={resendOne.loading}
							onclick={() => resendOne.run(email.address)}
						>
							Resend link
						</Button>
					{/if}
					{#if !email.primary}
						<Button
							variant="danger"
							icon={Trash}
							disabled={deleteOne.loading}
							onclick={() => confirmDelete(email.address)}
						>
							Delete
						</Button>
					{/if}
				</SettingsRow>
			{/each}
		</SettingsList>
	{/if}

	<ErrorAlert label={resendOne.error ?? setPrimaryOne.error ?? deleteOne.error} />
</div>

<ConfirmModal
	bind:open={deleteConfirmOpen}
	title="Delete email?"
	description={emailPendingDelete
		? `Are you sure you want to delete ${emailPendingDelete}?`
		: undefined}
	confirmLabel="Delete"
	loading={deleteOne.loading}
	onconfirm={removeSelected}
/>
