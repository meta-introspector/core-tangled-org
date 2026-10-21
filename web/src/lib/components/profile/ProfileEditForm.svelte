<script lang="ts">
	import { untrack } from "svelte";
	import Check from "$icon/check";
	import Link from "$icon/link";
	import MapPin from "$icon/map-pin";
	import X from "$icon/x";
	import Button from "#lib/components/ui/Button.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Textarea from "#lib/components/ui/Textarea.svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { PROFILE_LIMITS, putProfile, uploadProfileAvatar } from "#lib/api/profile.ts";
	import { awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { LINK_SLOTS, normalizeProfileLink } from "#lib/api/profileSettings.ts";
	import { bumpAvatar } from "#lib/avatar.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import { createAction } from "#lib/action.svelte.ts";

	interface Props {
		profile: ProfileRecord | null;
		avatarFile?: File | null;
		avatarError?: string;
		onSaved: (record: ProfileRecord) => void;
		onCancel: () => void;
	}

	let { profile, avatarFile, avatarError, onSaved, onCancel }: Props = $props();

	const auth = getAuth();

	// seed once; the profile prop can't change while the form is open.
	const seed = untrack(() => profile);
	let description = $state(seed?.description ?? "");
	let pronouns = $state(seed?.pronouns ?? "");
	let location = $state(seed?.location ?? "");
	let links = $state(
		Array.from({ length: LINK_SLOTS }, (_, index) => ({
			value: (seed?.links?.[index] as string | undefined) ?? "",
			error: undefined as string | undefined
		}))
	);
	const uid = $props.id();

	const checkLinks = () =>
		links.map((link) => {
			try {
				const normalized = normalizeProfileLink(link.value);
				link.error = undefined;
				return normalized;
			} catch (cause) {
				link.error = cause instanceof Error ? cause.message : String(cause);
				return undefined;
			}
		});

	const save = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		const agent = auth.agent;
		if (!agent) return;
		const checked = checkLinks();
		if (links.some((link) => link.error)) return;
		const cleanLinks = checked.filter((link) => link !== undefined);
		const avatar = avatarFile ? await uploadProfileAvatar(agent, avatarFile) : profile?.avatar;
		const record: ProfileRecord = {
			...profile,
			$type: "org.tangled.actor.profile",
			avatar,
			description: description.trim() || undefined,
			pronouns: pronouns.trim() || undefined,
			location: location.trim() || undefined,
			links: cleanLinks.length > 0 ? (cleanLinks as ProfileRecord["links"]) : undefined
		};
		const written = await putProfile(agent, record);
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await awaitIndexedOrSaved(ctx, written);
		if (avatarFile) bumpAvatar(agent.sub);
		onSaved(record);
	});
</script>

<form class="my-xs flex max-w-full flex-col gap-md typography-paragraph-small" onsubmit={save.run}>
	{#if avatarError}
		<p class="typography-paragraph-small text-foreground-danger">{avatarError}</p>
	{:else if avatarFile}
		<p class="typography-paragraph-small text-foreground-muted">
			{avatarFile.name} will be uploaded when you save.
		</p>
	{/if}
	<Field label="Bio" labelCase="normal">
		{#snippet children({ id })}
			<Textarea
				{id}
				rows={3}
				resizeable
				placeholder="Write a bio"
				maxlength={PROFILE_LIMITS.description}
				bind:value={description}
			/>
		{/snippet}
	</Field>

	<Field label="Pronouns" labelCase="normal">
		{#snippet children({ id })}
			<Input
				{id}
				placeholder="they/them"
				maxlength={PROFILE_LIMITS.pronouns}
				bind:value={pronouns}
			/>
		{/snippet}
	</Field>

	<Field label="Location" labelCase="normal">
		{#snippet children({ id })}
			<Input
				{id}
				iconLeft={MapPin}
				maxlength={PROFILE_LIMITS.location}
				bind:value={location}
			/>
		{/snippet}
	</Field>

	<div class="flex flex-col gap-2xs">
		<span>Social links</span>
		{#each links as link, index (index)}
			<Input
				data-testid="socialLink"
				data-index={index}
				iconLeft={Link}
				placeholder={`Social link ${index + 1}`}
				label={`Social link ${index + 1}`}
				error={!!link.error}
				aria-describedby={link.error ? `${uid}-link-${index}-error` : undefined}
				oninput={() => (link.error = undefined)}
				bind:value={link.value}
			/>
			{#if link.error}
				<p
					id={`${uid}-link-${index}-error`}
					class="typography-paragraph-small text-foreground-danger"
				>
					{link.error}
				</p>
			{/if}
		{/each}
	</div>

	{#if save.error}
		<p class="typography-paragraph-small text-foreground-danger">{save.error}</p>
	{/if}

	<div class="flex items-center justify-between gap-xs">
		<Button
			variant="default"
			class="w-full gap-xs"
			disabled={save.loading}
			onclick={onCancel}
			icon={X}
		>
			Cancel
		</Button>
		<Button
			type="submit"
			variant="default"
			class="w-full gap-xs"
			loading={save.loading}
			icon={Check}
		>
			Save
		</Button>
	</div>
</form>
