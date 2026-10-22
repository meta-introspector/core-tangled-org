<script lang="ts">
	import type { Snippet } from "svelte";
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { resolveMiniDoc } from "#lib/api/identity.ts";
	import { PROFILE_LIMITS } from "#lib/api/profile.ts";
	import {
		compactLinks,
		formFromProfile,
		profileFromForm,
		visibleLinkCount
	} from "#lib/api/profileSettings.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { guardUnsavedChanges } from "#lib/unsavedChanges.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "#lib/components/settings/SettingsSaveBar.svelte";
	import CodeChip from "#lib/components/settings/CodeChip.svelte";
	import PinnedReposEditor from "#lib/components/settings/PinnedReposEditor.svelte";
	import Pencil from "$icon/pencil";

	interface Props {
		did?: string;
		handle?: string;
		profile: ProfileRecord | null;
		avatarHref: string;
		description?: string;
		organization?: boolean;
		error?: string;
		onsave: (record: ProfileRecord) => Promise<void>;
		handleAction?: Snippet;
		children?: Snippet;
	}

	let {
		did,
		handle,
		profile,
		avatarHref,
		description,
		organization = false,
		error,
		onsave,
		handleAction,
		children
	}: Props = $props();

	const auth = getAuth();
	const pds = createLoad(async () => {
		if (!did) return null;
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		return (await resolveMiniDoc(ctx, did)).pds;
	});

	const initial = $derived(formFromProfile(profile));
	// eslint-disable-next-line svelte/prefer-writable-derived
	let form = $state(formFromProfile(null));
	$effect(() => {
		form = structuredClone(initial);
	});

	const dirty = $derived(JSON.stringify(form) !== JSON.stringify(initial));
	guardUnsavedChanges(() => dirty);
	const reset = () => (form = structuredClone(initial));
	const save = createAction(() => onsave(profileFromForm($state.snapshot(form), profile)));
</script>

<SettingsHeader title="Profile" {description}>
	{#snippet action()}
		<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={() => save.run()} />
	{/snippet}
</SettingsHeader>

<div class="@container w-full">
	<div class="flex w-full flex-col gap-3xl">
		<ErrorAlert label={error ?? save.error} />

		<div class="grid w-full gap-3xl @min-[40rem]:grid-cols-2 @min-[40rem]:items-start">
			<div class="flex min-w-0 flex-col gap-3xl">
				<SettingsSection title="Details">
					<div class="flex w-full flex-col items-center gap-xs pb-md">
						<Avatar {did} {handle} size="full" pixels={158} class="size-39.5" />
						<Button icon={Pencil} href={resolve(avatarHref as "/")}
							>Change avatar</Button
						>
					</div>
					<SettingsRow title="Bio" stack>
						<Input
							bind:value={form.description}
							label="Bio"
							placeholder="Write a bio"
							maxlength={PROFILE_LIMITS.description}
							class="w-full sm:w-80 @min-[40rem]:w-56"
						/>
					</SettingsRow>
					{#if !organization}
						<SettingsRow title="Pronouns" stack>
							<Input
								bind:value={form.pronouns}
								label="Pronouns"
								placeholder="they/them"
								maxlength={PROFILE_LIMITS.pronouns}
								class="w-full sm:w-80 @min-[40rem]:w-56"
							/>
						</SettingsRow>
					{/if}
					<SettingsRow title="Location" stack>
						<Input
							bind:value={form.location}
							label="Location"
							placeholder="Anywhere"
							maxlength={PROFILE_LIMITS.location}
							class="w-full sm:w-80 @min-[40rem]:w-56"
						/>
					</SettingsRow>
				</SettingsSection>

				<SettingsSection title="Account">
					<SettingsRow title="Handle" stack>
						<CodeChip class="min-w-0 break-all max-sm:flex-1">{handle || "…"}</CodeChip>
						{@render handleAction?.()}
					</SettingsRow>
					<SettingsRow title="Decentralized Identifier (DID)" stack>
						<CodeChip class="w-full break-all sm:w-auto">{did ?? "…"}</CodeChip>
					</SettingsRow>
					<SettingsRow title="Personal Data Server (PDS)" stack>
						<CodeChip class="w-full break-all sm:w-auto">{pds.data ?? "…"}</CodeChip>
					</SettingsRow>
					{#if !organization}
						<SettingsRow
							title="Organization layout"
							description="Show your profile as an organization instead of a personal profile."
							stack
						>
							<Toggle
								bind:checked={form.isOrganization}
								aria-label="Organization layout"
							/>
						</SettingsRow>
					{/if}
				</SettingsSection>
			</div>

			<div class="flex min-w-0 flex-col gap-3xl">
				<SettingsSection title="Social links">
					<div class="flex w-full flex-col gap-xs">
						{#each form.links.slice(0, visibleLinkCount(form.links)) as _, i (i)}
							<Input
								data-testid="formLink"
								data-index={i}
								bind:value={form.links[i]}
								label="Link {i + 1}"
								placeholder={form.links[i] === "" && i > 0
									? "Click to add another link"
									: "https://example.com"}
								onblur={() => (form.links = compactLinks(form.links))}
							/>
						{/each}
					</div>
				</SettingsSection>

				{#if !organization && did && handle}
					<SettingsSection title="Pinned repositories">
						<PinnedReposEditor bind:keys={form.pinned} {did} {handle} />
					</SettingsSection>
				{/if}
			</div>
		</div>

		{@render children?.()}
	</div>
</div>

<div class="flex w-full flex-wrap justify-end gap-md">
	<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={() => save.run()} />
</div>
