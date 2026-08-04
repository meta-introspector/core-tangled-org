<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { getAuth } from "$lib/auth.svelte";
	import { createSpindleClient, addSecret } from "$lib/api/spindle";
	import { createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import FormRow from "$lib/components/settings/FormRow.svelte";
	import FormActions from "$lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import X from "$icon/x";

	let { data } = $props();

	const auth = getAuth();
	const back = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/settings/pipelines`);
	const spindleHost = $derived(data.repo.spindle);
	const repoUri = $derived(data.repo.uri);

	let name = $state("");
	let value = $state("");
	const valid = $derived(name.trim().length > 0 && value.length > 0 && !!spindleHost);

	const create = createAction(async () => {
		const agent = auth.agent;
		const host = spindleHost;
		const uri = repoUri;
		if (!agent || !host || !uri) throw new Error("No spindle is configured for this repository.");
		await addSecret(createSpindleClient(host, agent), uri, name.trim(), value);
		await goto(resolve(back as "/"));
	});
</script>

<DrillDown
	backLabel="Pipelines"
	backHref={back}
	title="Add secret"
	description="Secrets are available as environment variables in the workflow."
>
	{#if create.error}
		<ErrorAlert label={create.error} />
	{/if}

	<SettingsList padding="tight">
		<FormRow label="Name" for="secret-name">
			<Input id="secret-name" bind:value={name} placeholder="SECRET_NAME" />
		</FormRow>
		<FormRow label="Value" for="secret-value">
			<Input id="secret-value" bind:value placeholder="very important secret" />
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href={resolve(back as "/")} icon={X}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			loading={create.loading}
			disabled={!valid}
			onclick={create.run}
		>
			Add
		</Button>
	</FormActions>
</DrillDown>
