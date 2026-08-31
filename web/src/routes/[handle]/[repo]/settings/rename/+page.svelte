<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import Button from "$lib/components/ui/Button.svelte";
	import CopyButton from "$lib/components/ui/CopyButton.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "$lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import FormRow from "$lib/components/settings/FormRow.svelte";
	import FormActions from "$lib/components/settings/FormActions.svelte";
	import Plus from "$icon/plus";
	import X from "$icon/x";

	let { data } = $props();

	let name = $state("");

	// mocked — renaming is not wired up yet
	const submit = () => {
		void Promise.resolve(data.repo).then((repo) => {
			void goto(resolve(`/${repo.ownerHandle}/${repo.name}/settings` as "/"));
		});
	};
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	{@const back = `/${repo.ownerHandle}/${repo.name}/settings`}
	{@const did = repo.ownerDid}
	<!-- these survive a rename, handle-based ones don't -->
	{@const stableUrls = [`https://tangled.org/${did}`, `git@tangled.org:${did}`]}
	{@const valid = name.trim().length > 0 && name.trim() !== repo.name}
	<DrillDown
		backLabel="General"
		backHref={back}
		title="Rename repository"
		description={[
			"Existing git remotes that use the old name will break.",
			"Use the stable, DID-based URLs below to avoid breakage on future renames."
		]}
	>
		<div class="flex w-full flex-col gap-1">
			{#each stableUrls as url (url)}
				<div class="flex items-center gap-2">
					<code
						class="typography-monospace-regular font-mono break-all text-foreground-default"
					>
						{url}
					</code>
					<CopyButton
						value={url}
						size="mini"
						label="Copy {url}"
						class="text-foreground-muted hover:text-foreground-default"
					/>
				</div>
			{/each}
		</div>

		<SettingsList padding="small">
			<FormRow label="Name" for="repo-name">
				<Input id="repo-name" bind:value={name} placeholder="great-project" />
			</FormRow>
		</SettingsList>

		<FormActions>
			<Button href={resolve(back as "/")} icon={X}>Cancel</Button>
			<Button variant="primary" icon={Plus} disabled={!valid} onclick={submit}>Add</Button>
		</FormActions>
	</DrillDown>
</Pending>
