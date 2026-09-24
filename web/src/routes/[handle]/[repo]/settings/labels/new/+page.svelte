<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction } from "$lib/action.svelte";
	import { awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { createBobbinClient } from "$lib/api/client";
	import { createLabelDefinition, deleteLabelDefinition } from "$lib/api/labels";
	import { saveRepoRecord } from "$lib/api/repoSettings";
	import { getAuth } from "$lib/auth.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Radio from "$lib/components/ui/Radio.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import FormRow from "$lib/components/settings/FormRow.svelte";
	import FormActions from "$lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import X from "$icon/x";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);

	const COLORS = [
		"#ef4444",
		"#3b82f6",
		"#22c55e",
		"#f59e0b",
		"#8b5cf6",
		"#ec4899",
		"#06b6d4",
		"#6b7280"
	];

	let type = $state<"basic" | "key-value">("basic");
	let name = $state("");
	let issues = $state(true);
	let pulls = $state(true);
	let color = $state(COLORS[0]);

	const valid = $derived(name.trim().length > 0 && (issues || pulls));

	const create = createAction(async () => {
		const agent = auth.agent;
		if (!agent || !valid) return;
		const written = await createLabelDefinition(agent, {
			name: name.trim(),
			color,
			issues,
			pulls,
			keyValue: type === "key-value"
		});
		await awaitIndexedOrSaved(
			createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl }),
			written
		);
		try {
			await saveRepoRecord(agent, data.publicConfig.bobbinUrl, data.record, {
				labels: [...(data.record.value.labels ?? []), written.uri]
			});
		} catch (cause) {
			// roll back the orphaned definition; an unsubscribed label is invisible
			await deleteLabelDefinition(agent, written.uri).catch(() => {});
			throw cause;
		}
		await goto(resolve(back as "/"), { invalidateAll: true });
	});
</script>

<DrillDown backLabel="General" backHref={back} title="Add custom label">
	<ErrorAlert label={create.error} />

	<SettingsList padding="small">
		<FormRow
			label="Label type"
			description={[
				"Basic labels can have a name and a color.",
				"Key-value labels are more detailed, they can have a key and an associated value.",
				"You may define additional constraints on label values."
			]}
		>
			<div class="flex items-center gap-xl">
				<Radio value="basic" bind:group={type} name="label-type">Basic</Radio>
				<Radio value="key-value" bind:group={type} name="label-type">Key-value</Radio>
			</div>
		</FormRow>

		<FormRow label="Name" for="label-name">
			<Input id="label-name" bind:value={name} placeholder="improvement" />
		</FormRow>

		<FormRow label="Scope" align="start">
			<div class="flex flex-col gap-2xs">
				<Checkbox bind:checked={issues}>Issues</Checkbox>
				<Checkbox bind:checked={pulls}>Pull requests</Checkbox>
			</div>
		</FormRow>

		<FormRow label="Color">
			<div class="flex items-center gap-xs">
				{#each COLORS as swatch (swatch)}
					<button
						type="button"
						onclick={() => (color = swatch)}
						aria-label="Use colour {swatch}"
						aria-pressed={color === swatch}
						class="size-sm cursor-pointer rounded-full transition-shadow {color ===
						swatch
							? 'ring-1 ring-foreground-default ring-offset-2 ring-offset-background-default'
							: ''}"
						style="background-color: {swatch}"
					></button>
				{/each}
			</div>
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href={resolve(back as "/")} icon={X}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={!valid}
			loading={create.loading}
			onclick={create.run}>Add</Button
		>
	</FormActions>
</DrillDown>
