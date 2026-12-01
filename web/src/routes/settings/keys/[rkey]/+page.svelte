<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import {
		keyUsages,
		PUBLIC_KEY_COLLECTION,
		sshFingerprint,
		updatePubKeyUsages,
		type KeyUsage,
		type PublicKeyRecord
	} from "#lib/api/settings.ts";
	import { readRecord } from "#lib/api/write.ts";
	import { recordKeyOf } from "#lib/api/syntax.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import KeyUsagesField from "#lib/components/settings/KeyUsagesField.svelte";
	import Check from "$icon/check";
	import X from "$icon/x";

	const auth = getAuth();
	const rkey = $derived(page.params.rkey ?? "");

	let usages = $state<KeyUsage[]>([]);

	const loaded = createLoad(async () => {
		const agent = auth.agent;
		if (!agent) return null;
		const found = await readRecord<PublicKeyRecord>(
			agent,
			PUBLIC_KEY_COLLECTION,
			recordKeyOf(rkey)
		);
		if (!found) throw new Error("This key no longer exists.");
		usages = keyUsages(found.value);
		return { key: found.value, fingerprint: await sshFingerprint(found.value.publicKey) };
	});

	const save = createAction(async () => {
		if (!auth.agent || usages.length === 0) return;
		const written = await updatePubKeyUsages(auth.agent, rkey, usages);
		await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: auth.bobbinUrl }), written);
		await goto(resolve("/settings/keys"));
	});
</script>

<DrillDown
	backLabel="Keys"
	backHref="/settings/keys"
	title={loaded.data ? `Edit ${loaded.data.key.name}` : "Edit SSH key"}
	description="Choose what this key is used for."
>
	<ErrorAlert label={loaded.error} />
	<ErrorAlert label={save.error} />

	{#if loaded.data}
		<SettingsList padding="small">
			{@const shown = loaded.data.fingerprint ?? loaded.data.key.publicKey}
			<FormRow label="Key">
				<span class="typography-monospace-regular break-all text-foreground-muted"
					>{shown}</span
				>
			</FormRow>
			<FormRow label="Use for" align="start">
				<KeyUsagesField bind:usages disabled={save.loading} />
			</FormRow>
		</SettingsList>

		<FormActions>
			<Button href="/settings/keys" icon={X}>Cancel</Button>
			<Button
				variant="primary"
				icon={Check}
				disabled={usages.length === 0}
				loading={save.loading}
				onclick={save.run}
			>
				Save
			</Button>
		</FormActions>
	{/if}
</DrillDown>
