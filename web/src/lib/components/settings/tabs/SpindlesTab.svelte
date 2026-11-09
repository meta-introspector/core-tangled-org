<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { sampleSpindles } from "#lib/components/settings/tabs/SpindlesTab.samples.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { editSavedServices, getPreferences } from "#lib/api/preferences.ts";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import DocsButton from "#lib/components/settings/DocsButton.svelte";
	import Plus from "$icon/plus";
	import Trash from "$icon/trash-2";
	import Spool from "$icon/spool";

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	const loaded = createLoad(async (): Promise<string[]> => {
		const agent = auth.agent;
		if (!agent) return [];
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl, agent });
		return (await getPreferences(ctx)).spindles;
	});

	const remove = createAction(async (host: string) => {
		const agent = auth.agent;
		if (!agent) return;
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl, agent });
		const kept = await editSavedServices(ctx, "spindles", (hosts) =>
			hosts.filter((candidate) => candidate !== host)
		);
		loaded.update(() => kept);
	});
</script>

<SettingsHeader
	title="Spindles"
	description="Spindles are small CI runners. The spindles you save here are the ones offered to you when creating a repository or configuring its pipelines."
/>

<div class="flex w-full flex-col gap-md">
	<SettingsToolbar>
		{#snippet start()}
			<DocsButton href="https://docs.tangled.org/spindles" />
		{/snippet}
		{#snippet end()}
			<Button href="/settings/spindles/new" icon={Plus}>Add a spindle</Button>
		{/snippet}
	</SettingsToolbar>

	<ErrorAlert label={loaded.error} />
	<ErrorAlert label={remove.error} />

	<Skeleton
		id={user ? `settings-spindles:${user.did}` : undefined}
		data={loaded.data}
		error={loaded.error}
		empty={loaded.data?.length === 0}
		sample={sampleSpindles}
	>
		{#snippet children(data: string[])}
			<SettingsList>
				{#each data as spindle (spindle)}
					<SettingsRow icon={Spool} title={spindle} stack>
						<Button
							data-host={spindle}
							variant="destructive"
							icon={Trash}
							loading={remove.loading && remove.args?.[0] === spindle}
							onclick={() => remove.run(spindle)}
						>
							Remove
						</Button>
					</SettingsRow>
				{/each}
			</SettingsList>
		{/snippet}
		{#snippet emptyMessage()}
			<SettingsEmpty message="No spindles saved yet" />
		{/snippet}
	</Skeleton>
</div>
