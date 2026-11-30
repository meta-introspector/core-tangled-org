<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { getAuth } from "#lib/auth.svelte.ts";
	import {
		createPubKey,
		ensureNewSshKey,
		isSshPublicKey,
		KEY_USAGES,
		listPubKeys,
		sshFingerprint,
		type KeyUsage
	} from "#lib/api/settings.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import KeyUsagesField from "#lib/components/settings/KeyUsagesField.svelte";
	import Plus from "$icon/plus";
	import Cross from "$icon/cross";

	const auth = getAuth();

	let name = $state("");
	let key = $state("");
	let usages = $state<KeyUsage[]>([...KEY_USAGES]);

	const valid = $derived(name.trim().length > 0 && key.trim().length > 0 && usages.length > 0);

	const save = createAction(async () => {
		if (!auth.agent || !valid) return;
		if (!isSshPublicKey(key)) throw new Error("That isn't an SSH public key.");
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		const existing = await listPubKeys(ctx, auth.agent.sub);
		await ensureNewSshKey(
			key,
			await Promise.all(existing.map(({ value }) => sshFingerprint(value.publicKey)))
		);
		const written = await createPubKey(auth.agent, name.trim(), key.trim(), usages);
		await awaitIndexedOrSaved(ctx, written);
		await goto(resolve("/settings/keys"));
	});
	const submit = save.run;
</script>

<DrillDown
	backLabel="Keys"
	backHref="/settings/keys"
	title="Add SSH key"
	description="SSH keys let you push to repositories on knots you're a member of and sign commits."
>
	<ErrorAlert label={save.error} />

	<SettingsList padding="small">
		<FormRow label="Title" for="key-title">
			<Input id="key-title" bind:value={name} placeholder="Work laptop" />
		</FormRow>
		<FormRow label="Key" for="key-value">
			<Input id="key-value" bind:value={key} placeholder="ssh-ed25519 AAAAB3NzaC1yc2E…" />
		</FormRow>
		<FormRow label="Use for" align="start">
			<KeyUsagesField bind:usages />
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href="/settings/keys" icon={Cross}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={!valid}
			loading={save.loading}
			onclick={submit}
		>
			Add
		</Button>
	</FormActions>
</DrillDown>
