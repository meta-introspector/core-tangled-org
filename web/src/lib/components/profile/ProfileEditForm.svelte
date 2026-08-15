<script lang="ts">
	import { untrack } from "svelte";
	import Check from "$icon/check";
	import Link from "$icon/link";
	import MapPin from "$icon/map-pin";
	import X from "$icon/x";
	import Button from "$lib/components/ui/Button.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { putProfile } from "$lib/api/profile";
	import type { ProfileRecord } from "$lib/api/records";
	import { createAction } from "$lib/action.svelte";

	interface Props {
		profile: ProfileRecord | null;
		onSaved: (record: ProfileRecord) => void;
		onCancel: () => void;
	}

	let { profile, onSaved, onCancel }: Props = $props();

	const auth = getAuth();

	// this sets the initial value one time. the profile prop cannot change while the form is open.
	const seed = untrack(() => profile);
	let description = $state(seed?.description ?? "");
	let pronouns = $state(seed?.pronouns ?? "");
	let location = $state(seed?.location ?? "");
	let bluesky = $state(seed?.bluesky ?? false);
	let links = $state(
		Array.from({ length: 5 }, (_, index) => ({
			// SAFETY: the profile lexicon types links as a list of strings.
			value: (seed?.links?.[index] as string | undefined) ?? ""
		}))
	);
	const inputClass =
		"w-full rounded border border-border-default bg-background-default px-2 py-1 outline-none focus:border-border-strong focus:ring-1 focus:ring-border-strong";

	const save = createAction(
		async (event: SubmitEvent) => {
			event.preventDefault();
			const agent = auth.agent;
			if (!agent) return;
			const cleanLinks = links.map((link) => link.value.trim()).filter(Boolean);
			// put replaces the whole record, so keep the fields the form does not edit (avatar,
			// pins, stats).
			const record: ProfileRecord = {
				...profile,
				$type: "sh.tangled.actor.profile",
				bluesky,
				description: description.trim() || undefined,
				pronouns: pronouns.trim() || undefined,
				location: location.trim() || undefined,
				// SAFETY: the lexicon caps the list length; cleanLinks is already trimmed to it.
				links: cleanLinks.length > 0 ? (cleanLinks as ProfileRecord["links"]) : undefined
			};
			await putProfile(agent, record);
			onSaved(record);
		},
		() => "Could not save profile. Try again."
	);
</script>

<form class="my-2 flex max-w-full flex-col gap-4 typography-paragraph-small" onsubmit={save.run}>
	<div class="flex flex-col gap-1">
		<label for="profile-bio">Bio</label>
		<textarea
			id="profile-bio"
			class={inputClass}
			rows="3"
			placeholder="Write a bio"
			bind:value={description}></textarea>
	</div>

	<div class="flex flex-col gap-1">
		<label for="profile-pronouns">Pronouns</label>
		<input
			id="profile-pronouns"
			type="text"
			class={inputClass}
			placeholder="they/them"
			bind:value={pronouns}
		/>
	</div>

	<div class="flex flex-col gap-1">
		<label for="profile-location">Location</label>
		<div class="flex w-full items-center gap-2">
			<MapPin class="size-4 shrink-0" aria-hidden="true" />
			<input id="profile-location" type="text" class={inputClass} bind:value={location} />
		</div>
	</div>

	<div class="flex flex-col gap-1">
		<span>Social links</span>
		<label class="flex items-center gap-2 py-1">
			<input type="checkbox" bind:checked={bluesky} />
			Link to Bluesky account
		</label>
		{#each links as link, index (index)}
			<div class="flex w-full items-center gap-2">
				<Link class="size-4 shrink-0" aria-hidden="true" />
				<input
					type="text"
					class={inputClass}
					placeholder={`Social link ${index + 1}`}
					bind:value={link.value}
				/>
			</div>
		{/each}
	</div>

	{#if save.error}
		<p class="typography-paragraph-small text-foreground-danger">{save.error}</p>
	{/if}

	<div class="flex items-center justify-between gap-2">
		<Button type="submit" variant="default" class="w-full gap-2" loading={save.loading}>
			<Check class="size-4" aria-hidden="true" />
			Save
		</Button>
		<Button variant="default" class="w-full gap-2" disabled={save.loading} onclick={onCancel}>
			<X class="size-4" aria-hidden="true" />
			Cancel
		</Button>
	</div>
</form>
