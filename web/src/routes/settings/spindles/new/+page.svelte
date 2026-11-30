<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
	import { editSavedServices, hostOf } from "#lib/api/preferences.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import Cross from "$icon/cross";

	const auth = getAuth();

	let address = $state("");
	const host = $derived(hostOf(address));
	const valid = $derived(host.length > 0);

	const save = createAction(async () => {
		const agent = auth.agent;
		if (!agent || !valid) return;
		const ctx = createAuthenticatedBobbinClient(auth, agent);
		await editSavedServices(ctx, "spindles", (hosts) =>
			hosts.includes(host) ? hosts : [...hosts, host]
		);
		await goto(resolve("/settings/spindles"));
	});
	const submit = save.run;
</script>

<DrillDown
	backLabel="Spindles"
	backHref="/settings/spindles"
	title="Add a spindle"
	description="Enter the hostname of a spindle to keep it on hand when configuring pipelines."
>
	<ErrorAlert label={save.error} />

	<SettingsList padding="small">
		<FormRow label="Spindle address" for="spindle-address">
			<Input id="spindle-address" bind:value={address} placeholder="spindle.example.com" />
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href="/settings/spindles" icon={Cross}>Cancel</Button>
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
