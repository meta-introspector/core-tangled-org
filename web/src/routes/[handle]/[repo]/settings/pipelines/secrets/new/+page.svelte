<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { addSecret } from "#lib/api/secrets.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Textarea from "#lib/components/ui/Textarea.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import Cross from "$icon/cross";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings/pipelines`);

	let name = $state("");
	let value = $state("");
	const valid = $derived(name.trim().length > 0 && value.length > 0);

	const add = createAction(async () => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent || !valid) return;
		if (!repo.spindle) throw new Error("This repository has no spindle to store secrets on.");
		const target = spindleTargetOf(repo);
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		await addSecret(agent, new URL(serviceUrlFor(repo.spindle)), target, name.trim(), value);
		await goto(resolve(back as "/"), { refreshAll: true });
	});
</script>

<DrillDown
	backLabel="Pipelines"
	backHref={back}
	title="Add secret"
	description="Secrets are available as environment variables in the workflow."
>
	<ErrorAlert label={add.error} />

	<SettingsList padding="small">
		<FormRow label="Name" for="secret-name">
			<Input id="secret-name" bind:value={name} placeholder="SECRET_NAME" />
		</FormRow>
		<FormRow label="Value" for="secret-value">
			<Textarea
				id="secret-value"
				bind:value
				size="small"
				resizeable
				maxlength={4096}
				placeholder="very important secret"
			/>
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href={resolve(back as "/")} icon={Cross}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={!valid}
			loading={add.loading}
			onclick={add.run}>Add</Button
		>
	</FormActions>
</DrillDown>
