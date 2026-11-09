<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { sampleKnots } from "#lib/components/settings/tabs/KnotsTab.samples.ts";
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
	import Server from "$icon/server";

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	const loaded = createLoad(async (): Promise<string[]> => {
		const agent = auth.agent;
		if (!agent) return [];
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl, agent });
		return (await getPreferences(ctx)).knots;
	});

	const remove = createAction(async (host: string) => {
		const agent = auth.agent;
		if (!agent) return;
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl, agent });
		const kept = await editSavedServices(ctx, "knots", (hosts) =>
			hosts.filter((candidate) => candidate !== host)
		);
		loaded.update(() => kept);
	});
</script>

<SettingsHeader
	name="knots"
	title="Knots"
	description="Knots are lightweight headless servers that enable users to host Git repositories with ease. The knots you save here are the ones offered to you when creating a repository."
/>

<div class="flex w-full flex-col gap-md">
	<SettingsToolbar>
		{#snippet start()}
			<DocsButton href="https://docs.tangled.org/knots" />
		{/snippet}
		{#snippet end()}
			<Button href="/settings/knots/new" icon={Plus}>Add a knot</Button>
		{/snippet}
	</SettingsToolbar>

	<ErrorAlert label={loaded.error} />
	<ErrorAlert label={remove.error} />

	<Skeleton
		id={user ? `settings-knots:${user.did}` : undefined}
		data={loaded.data}
		error={loaded.error}
		empty={loaded.data?.length === 0}
		sample={sampleKnots}
	>
		{#snippet children(data: string[])}
			<SettingsList>
				{#each data as knot (knot)}
					<SettingsRow icon={Server} title={knot} stack>
						<Button
							data-host={knot}
							variant="destructive"
							icon={Trash}
							loading={remove.loading && remove.args?.[0] === knot}
							onclick={() => remove.run(knot)}
						>
							Remove
						</Button>
					</SettingsRow>
				{/each}
			</SettingsList>
		{/snippet}
		{#snippet emptyMessage()}
			<SettingsEmpty message="No knots saved yet" />
		{/snippet}
	</Skeleton>
</div>
