<script lang="ts">
	import { goto } from "$app/navigation";
	import { routePath } from "$lib/routes";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import FormRow from "$lib/components/settings/FormRow.svelte";
	import FormActions from "$lib/components/settings/FormActions.svelte";
	import Copy from "$icon/copy";
	import CopyCheck from "$icon/copy-check";
	import Plus from "$icon/plus";
	import X from "$icon/x";
	import { createCopyFeedback } from "$lib/copy.svelte";

	let { data } = $props();

	const back = $derived(`/${data.repo.ownerHandle}/${data.repo.name}/settings`);
	const did = $derived(data.repo.ownerDid);

	// this is the point of the screen. these urls stay valid after a rename, but a url
	// built on the handle does not
	const stableUrls = $derived([`https://tangled.org/${did}`, `git@tangled.org:${did}`]);

	const copyFeedback = createCopyFeedback();

	let name = $state("");
	const valid = $derived(name.trim().length > 0 && name.trim() !== data.repo.name);

	// mocked — renaming is not connected yet
	const submit = () => goto(routePath(back));
</script>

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
				<button
					type="button"
					onclick={() => void copyFeedback.copy(url)}
					aria-label="Copy {url}"
					class="cursor-pointer text-foreground-muted hover:text-foreground-default"
				>
					{#if copyFeedback.copied === url}
						<CopyCheck class="size-3.5" aria-hidden="true" />
					{:else}
						<Copy class="size-3.5" aria-hidden="true" />
					{/if}
				</button>
			</div>
		{/each}
	</div>

	<SettingsList padding="small">
		<FormRow label="Name" for="repo-name">
			<Input id="repo-name" bind:value={name} placeholder="great-project" />
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href={routePath(back)} icon={X}>Cancel</Button>
		<Button variant="primary" icon={Plus} disabled={!valid} onclick={submit}>Add</Button>
	</FormActions>
</DrillDown>
