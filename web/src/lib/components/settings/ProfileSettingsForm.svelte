<script lang="ts">
	import type { Snippet } from "svelte";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { resolveMiniDoc } from "#lib/api/identity.ts";
	import { listPublicMembers } from "#lib/api/organizations.ts";
	import { PROFILE_LIMITS } from "#lib/api/profile.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import {
		compactLinks,
		formFromProfile,
		normalizeProfileLink,
		profileFromForm,
		visibleLinkCount,
		type ProfileForm
	} from "#lib/api/profileSettings.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { guardUnsavedChanges } from "#lib/unsavedChanges.ts";
	import { pluralize } from "#lib/format.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Textarea from "#lib/components/ui/Textarea.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "#lib/components/settings/SettingsSaveBar.svelte";
	import CodeChip from "#lib/components/settings/CodeChip.svelte";
	import PinnedReposEditor from "#lib/components/profile/PinnedReposEditor.svelte";
	import Link from "$icon/link";
	import MapPin from "$icon/map-pin";
	import Pencil from "$icon/pencil";

	interface Props {
		did?: Did;
		handle?: Handle;
		profile: ProfileRecord | null;
		avatarHref: string;
		description?: string;
		organization?: boolean;
		error?: string;
		onsave: (record: ProfileRecord) => Promise<void>;
		extra?: { dirty: boolean; save: () => void | Promise<void>; reset: () => void };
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
		extra,
		handleAction,
		children
	}: Props = $props();

	const auth = getAuth();
	const pds = createLoad(async () => {
		if (!did) return null;
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		return (await resolveMiniDoc(ctx, did)).pds;
	});
	const listedMembers = createLoad(async () => {
		if (!did || organization) return [];
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		return listPublicMembers(ctx, didOf(did));
	});

	const initial = $derived(formFromProfile(profile));
	// eslint-disable-next-line svelte/prefer-writable-derived
	let form = $state(formFromProfile(null));
	let pin = $state.raw<{ did: Did | undefined; form: ProfileForm } | null>(null);
	const pinned = $derived(pin !== null && pin.did === did);
	const baseline = $derived($state.snapshot(pinned && pin ? pin.form : initial));
	$effect(() => {
		form = structuredClone(baseline);
	});

	const formDirty = $derived(JSON.stringify(form) !== JSON.stringify(baseline));
	const dirty = $derived(formDirty || !!extra?.dirty);
	guardUnsavedChanges(() => dirty);
	let checkLinks = $state(false);
	const invalidLink = (link: string) => {
		try {
			normalizeProfileLink(link);
			return false;
		} catch {
			return true;
		}
	};
	const reset = () => {
		form = structuredClone(baseline);
		checkLinks = false;
		extra?.reset();
	};
	const save = createAction(async () => {
		checkLinks = true;
		if (formDirty) {
			await onsave(profileFromForm($state.snapshot(form), profile));
			pin = { did, form: $state.snapshot(form) };
		}
		if (extra?.dirty) await extra.save();
	});
	const memberRecordsNotice = $derived.by(() => {
		const count = listedMembers.data?.length ?? 0;
		if (count === 0) return undefined;
		return `This account has ${pluralize(count, "member", "members")} but the profile doesn't actually say that it's an organization. Turn this on to show the members and be displayed properly.`;
	});
	const layoutDescription = $derived.by(() => {
		const lines = [
			baseline.isOrganization
				? "This account is shown as an organization. By turning this off, you will hide the org's members page. However under the hood if you have private members via Tranquil PDS delegation, those will stay; this is just about appearing as an organization account on Tangled."
				: "Show this account as an organization. By turning this on, you will give it the organization layout and a page to manage members."
		];
		if (!baseline.isOrganization && memberRecordsNotice) lines.push(memberRecordsNotice);
		return lines;
	});
</script>

<SettingsHeader title="Profile" {description}>
	{#snippet action()}
		<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={() => save.run()} />
	{/snippet}
</SettingsHeader>

<div class="flex w-full flex-col gap-3xl">
	<ErrorAlert label={error ?? save.error} />

	<SettingsSection>
		<div class="@container">
			<div class="grid grid-cols-1 gap-xl @min-[34rem]:grid-cols-[auto_minmax(0,1fr)]">
				<div class="flex flex-col items-center gap-sm">
					<Avatar {did} {handle} size="full" pixels={160} class="size-40" />
					<Button icon={Pencil} href={resolve(avatarHref as "/")}>Change avatar</Button>
				</div>

				<div class="@container">
					<div
						class="grid grid-cols-1 gap-md @min-[36rem]:grid-cols-2 @min-[36rem]:gap-xl"
					>
						<div class="flex flex-col gap-md">
							<Field label="Bio" labelCase="normal">
								{#snippet children({ id })}
									<Textarea
										{id}
										bind:value={form.description}
										rows={4}
										resizeable
										placeholder="Write a bio"
										maxlength={PROFILE_LIMITS.description}
									/>
								{/snippet}
							</Field>
							{#if !organization}
								<Field label="Pronouns" labelCase="normal">
									{#snippet children({ id })}
										<Input
											{id}
											bind:value={form.pronouns}
											placeholder="they/them"
											maxlength={PROFILE_LIMITS.pronouns}
										/>
									{/snippet}
								</Field>
							{/if}
							<Field label="Location" labelCase="normal">
								{#snippet children({ id })}
									<Input
										{id}
										bind:value={form.location}
										iconLeft={MapPin}
										placeholder="Anywhere"
										maxlength={PROFILE_LIMITS.location}
									/>
								{/snippet}
							</Field>
						</div>

						<Field label="Social links" labelCase="normal" group>
							<div class="flex flex-col gap-xs">
								{#each form.links.slice(0, visibleLinkCount(form.links)) as _, i (i)}
									<Input
										data-testid="formLink"
										data-index={i}
										bind:value={form.links[i]}
										error={checkLinks && invalidLink(form.links[i])}
										iconLeft={Link}
										label="Link {i + 1}"
										placeholder={form.links[i] === "" && i > 0
											? "Click to add another link"
											: "https://example.com"}
										onblur={() => (form.links = compactLinks(form.links))}
									/>
								{/each}
							</div>
						</Field>
					</div>
				</div>
			</div>
		</div>
	</SettingsSection>

	{#if !organization && did && handle}
		<SettingsSection title="Pinned repositories" framed={false}>
			<PinnedReposEditor bind:keys={form.pinned} {did} {handle} />
		</SettingsSection>
	{/if}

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
		<SettingsRow title="Organization layout" description={layoutDescription} stack>
			<Toggle bind:checked={form.isOrganization} aria-label="Organization layout" />
		</SettingsRow>
	</SettingsSection>

	{@render children?.()}
</div>

<div class="flex w-full flex-wrap justify-end gap-md">
	<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={() => save.run()} />
</div>
