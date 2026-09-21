<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { resolveMiniDoc } from "$lib/api/identity";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Toggle from "$lib/components/ui/Toggle.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import SettingsHeader from "$lib/components/settings/SettingsHeader.svelte";
	import SettingsSection from "$lib/components/settings/SettingsSection.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "$lib/components/settings/SettingsSaveBar.svelte";
	import CodeChip from "$lib/components/settings/CodeChip.svelte";
	import { createLoad } from "$lib/action.svelte";
	import Pencil from "$icon/pencil";
	import Trash from "$icon/trash-2";

	const auth = getAuth();
	const handle = $derived(decodeURIComponent(page.params.handle ?? ""));
	const base = $derived(`/${handle}/settings`);

	const identity = createLoad(async () => {
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		const doc = await resolveMiniDoc(ctx, handle);
		return { did: doc.did, pds: doc.pds };
	});

	// everything below is mocked — nothing is persisted yet
	const EMPTY = {
		description: "",
		location: "",
		bluesky: true,
		links: ["", "", ""],
		punchcard: true
	};

	let form = $state(structuredClone(EMPTY));

	const dirty = $derived(JSON.stringify(form) !== JSON.stringify(EMPTY));
	const reset = () => (form = structuredClone(EMPTY));

	let deleteConfirmOpen = $state(false);
</script>

<SettingsHeader title="Profile" description="How this organization appears across Tangled.">
	{#snippet action()}
		<SettingsSaveBar {dirty} onreset={reset} />
	{/snippet}
</SettingsHeader>

<div class="flex w-full flex-col gap-10">
	<SettingsSection>
		<div class="flex w-full flex-col items-center gap-2 pb-4">
			<Avatar did={identity.data?.did} {handle} size="full" class="size-39.5" />
			<Button icon={Pencil} href={resolve(`${base}/avatar` as "/")}>Change avatar</Button>
		</div>
		<SettingsRow title="Description" stack>
			<Input
				bind:value={form.description}
				label="Description"
				placeholder="What this organization works on"
				class="w-full sm:w-80"
			/>
		</SettingsRow>
		<SettingsRow title="Location" stack>
			<Input
				bind:value={form.location}
				label="Location"
				placeholder="Anywhere"
				class="w-full sm:w-80"
			/>
		</SettingsRow>
		<SettingsRow title="Links" align="start" stack>
			<div class="flex w-full flex-col gap-2 sm:w-80">
				{#each form.links.keys() as i (i)}
					<Input
						bind:value={form.links[i]}
						label="Link {i + 1}"
						placeholder="https://example.com"
					/>
				{/each}
			</div>
		</SettingsRow>
		<SettingsRow
			title="Show the Bluesky account"
			description="Adds this organization's Bluesky profile to its page."
			stack
		>
			<Toggle bind:checked={form.bluesky} aria-label="Show the Bluesky account" />
		</SettingsRow>
	</SettingsSection>

	<SettingsSection title="Identity">
		<SettingsRow title="Handle">
			<CodeChip>{handle || "…"}</CodeChip>
		</SettingsRow>
		<SettingsRow title="Decentralized Identifier (DID)" stack>
			<CodeChip class="w-full break-all sm:w-auto">{identity.data?.did ?? "…"}</CodeChip>
		</SettingsRow>
		<SettingsRow title="Data server (PDS)">
			<CodeChip class="break-all">{identity.data?.pds ?? "…"}</CodeChip>
		</SettingsRow>
	</SettingsSection>

	<SettingsSection title="Punchcard">
		<SettingsRow
			title="Show the punchcard"
			description="Displays the activity of this organization's members on its page."
			stack
		>
			<Toggle bind:checked={form.punchcard} aria-label="Show the punchcard" />
		</SettingsRow>
	</SettingsSection>

	<Separator />

	<SettingsSection title="Danger zone">
		<SettingsRow
			title="Delete"
			description="Removes this organization, its member list, and its repositories."
			stack
		>
			<Button variant="danger" icon={Trash} onclick={() => (deleteConfirmOpen = true)}>
				Delete organization
			</Button>
		</SettingsRow>
	</SettingsSection>
</div>

<div class="flex w-full justify-end">
	<SettingsSaveBar {dirty} onreset={reset} />
</div>

<ConfirmModal
	bind:open={deleteConfirmOpen}
	title="Delete organization?"
	description={`${handle} and its repositories leave Tangled for good. Members keep their own accounts.`}
	confirmLabel="Delete organization"
	onconfirm={() => (deleteConfirmOpen = false)}
/>
