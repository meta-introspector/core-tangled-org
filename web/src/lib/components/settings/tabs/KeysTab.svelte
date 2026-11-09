<script lang="ts">
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { awaitDeletedRecord } from "#lib/api/awaitRecord.ts";
	import {
		listPubKeys,
		deletePubKey,
		sshFingerprint,
		type ListedRecord,
		type PublicKeyRecord
	} from "#lib/api/settings.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { sampleKeys } from "#lib/components/settings/tabs/KeysTab.samples.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import Plus from "$icon/plus";
	import Trash from "$icon/trash-2";
	import Key from "$icon/key";

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	type KeysData = {
		keys: ListedRecord<PublicKeyRecord>[];
		fingerprints: Record<string, string>;
	};

	const loaded = createLoad(async (): Promise<KeysData> => {
		const serviceUrl = auth.bobbinUrl;
		const did = user?.did;
		if (!did) return { keys: [], fingerprints: {} };
		const ctx = createBobbinClient({ serviceUrl });
		const keys = await listPubKeys(ctx, did);
		const entries = await Promise.all(
			keys.map(async (k) => [k.rkey, await sshFingerprint(k.value.publicKey)] as const)
		);
		const fingerprints = Object.fromEntries(
			entries.filter(([, fp]) => fp !== null) as [string, string][]
		);
		return { keys, fingerprints };
	});

	const removeKey = createAction(async (key: ListedRecord<PublicKeyRecord>) => {
		const agent = auth.agent;
		if (!agent) return;
		const { uri } = await deletePubKey(agent, key.rkey);
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await awaitDeletedRecord(ctx, uri);
		// drop just this key from local state instead of refetching everything.
		loaded.update((data) => ({
			...data,
			keys: data.keys.filter((candidate) => candidate.rkey !== key.rkey)
		}));
	});

	let deleteConfirmOpen = $state(false);
	let keyPendingDelete = $state<ListedRecord<PublicKeyRecord> | null>(null);

	const confirmDelete = (key: ListedRecord<PublicKeyRecord>) => {
		if (!auth.agent || removeKey.loading) return;
		keyPendingDelete = key;
		deleteConfirmOpen = true;
	};

	const removeSelected = async () => {
		if (!keyPendingDelete) return;
		await removeKey.run(keyPendingDelete);
		if (!removeKey.error) deleteConfirmOpen = false;
	};
</script>

<SettingsHeader
	title="Keys"
	description="SSH public keys added here will be broadcasted to knots that you are a member of, allowing you to push to repositories there and verify commit signatures."
/>

<div class="flex w-full flex-col gap-md">
	<SettingsToolbar>
		{#snippet end()}
			<Button href="/settings/keys/new" icon={Plus}>Add key</Button>
		{/snippet}
	</SettingsToolbar>

	<ErrorAlert label={loaded.error} />
	<ErrorAlert label={removeKey.error} />

	<Skeleton
		id={user ? `settings-keys:${user.did}` : undefined}
		data={loaded.data}
		error={loaded.error}
		empty={loaded.data?.keys.length === 0}
		sample={sampleKeys}
	>
		{#snippet children(data: KeysData)}
			<SettingsList>
				{#each data.keys as k (k.rkey)}
					<SettingsRow icon={Key} title={k.value.name} stack>
						{#snippet meta()}
							{#if data.fingerprints[k.rkey]}
								<span
									data-testid="keyFingerprint"
									data-rkey={k.rkey}
									class="typography-monospace-regular break-all text-foreground-muted"
								>
									{data.fingerprints[k.rkey]}
								</span>
							{/if}
							<span class="typography-paragraph-regular text-foreground-muted">
								added <TimeAgo value={k.value.createdAt} variant="full" />
							</span>
						{/snippet}
						<Button
							variant="danger"
							icon={Trash}
							loading={removeKey.loading && removeKey.args?.[0].rkey === k.rkey}
							onclick={() => confirmDelete(k)}
						>
							Delete
						</Button>
					</SettingsRow>
				{/each}
			</SettingsList>
		{/snippet}
		{#snippet emptyMessage()}
			<SettingsEmpty message="No keys added yet" />
		{/snippet}
	</Skeleton>
</div>

<ConfirmModal
	bind:open={deleteConfirmOpen}
	title="Delete key?"
	description={keyPendingDelete
		? `Are you sure you want to delete the key ${keyPendingDelete.value.name}?`
		: undefined}
	confirmLabel="Delete"
	loading={removeKey.loading}
	onconfirm={removeSelected}
/>
