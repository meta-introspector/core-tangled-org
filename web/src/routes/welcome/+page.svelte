<script lang="ts">
	import Meta from "$lib/components/seo/Meta.svelte";
	import { browser } from "$app/environment";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { onDestroy, untrack } from "svelte";
	import X from "$icon/x";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { createBobbinClient } from "$lib/api/client";
	import { uploadProfileAvatar, putProfile } from "$lib/api/profile";
	import type { ProfileRecord } from "$lib/api/records";
	import { createPubKey, deletePubKey, sshFingerprint } from "$lib/api/settings";
	import { getAuth } from "$lib/auth.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Logo from "$lib/components/ui/Logo.svelte";
	import FinishStep from "$lib/components/welcome/FinishStep.svelte";
	import KeysStep, { type WelcomeKey } from "$lib/components/welcome/KeysStep.svelte";
	import ProfileStep, { type ProfileDraft } from "$lib/components/welcome/ProfileStep.svelte";
	import SocialStep from "$lib/components/welcome/SocialStep.svelte";
	import WelcomeCard from "$lib/components/welcome/WelcomeCard.svelte";
	import { LAST_STEP, WELCOME_STEPS, WELCOME_TOTAL } from "$lib/components/welcome/steps";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();
	const loadedProfile = untrack(() => data.profile?.value ?? null);
	const profileExists = loadedProfile !== null;
	const people = untrack(() => data.people ?? []);
	const repos = untrack(() => data.repos ?? []);
	const draft = $state<ProfileDraft>({
		description: loadedProfile?.description ?? "",
		pronouns: loadedProfile?.pronouns ?? "",
		website: loadedProfile?.links?.[0] ?? "",
		avatarFile: null
	});
	let keys = $state<WelcomeKey[]>(untrack(() => data.keys ?? []));
	let step = $state(0);
	let furthest = $state(0);
	let direction = $state(1);
	let savingProfile = $state(false);
	// the last draft actually written, so revisiting step one re-saves real edits
	// but advancing without changes stays a no-op
	let savedDraft = $state<string>();
	let profileError = $state<string>();
	let socialTouched = $state(
		untrack(
			() =>
				people.some((person) => person.viewerFollowRkey) ||
				repos.some((repo) => repo.viewerStarRkey)
		)
	);

	const profileComplete = $derived(
		(draft.avatarFile !== null || Boolean(loadedProfile?.avatar)) &&
			[draft.description, draft.pronouns, draft.website].every((value) => value.trim() !== "")
	);
	const nextReady = $derived(
		[profileComplete, socialTouched, keys.length > 0, true][step] ?? false
	);

	const draftSnapshot = (value: ProfileDraft) =>
		JSON.stringify([
			value.description.trim(),
			value.pronouns.trim(),
			value.website.trim(),
			value.avatarFile && [
				value.avatarFile.name,
				value.avatarFile.size,
				value.avatarFile.lastModified
			]
		]);
	const emptyDraft = draftSnapshot({
		description: "",
		pronouns: "",
		website: "",
		avatarFile: null
	});

	const go = (to: number) => {
		if (to < 0 || to >= WELCOME_TOTAL || savingProfile) return;
		direction = to > step ? 1 : -1;
		step = to;
		furthest = Math.max(furthest, to);
	};

	const persistProfile = async (saveDraft: boolean): Promise<boolean> => {
		const snapshot = draftSnapshot(draft);
		if (saveDraft && snapshot === savedDraft) return true;
		// the placeholder record is only for accounts that never had a profile and
		// never typed anything; it must never overwrite a saved draft
		if (!saveDraft && (profileExists || savedDraft !== undefined)) return true;
		const agent = auth.agent;
		if (!agent) {
			profileError = "Your session is still loading. Try again.";
			return false;
		}

		savingProfile = true;
		profileError = undefined;
		try {
			let record: ProfileRecord;
			if (!saveDraft) {
				record = { $type: "sh.tangled.actor.profile", bluesky: false };
			} else {
				const website = draft.website.trim();
				let firstLink: string | undefined;
				if (website) {
					const url = new URL(
						/^[a-z][a-z\d+.-]*:/i.test(website) ? website : `https://${website}`
					);
					if (url.protocol !== "http:" && url.protocol !== "https:") {
						throw new Error("Website must use http or https.");
					}
					firstLink = url.toString();
				}
				const remainingLinks = loadedProfile?.links?.slice(1) ?? [];
				const links = firstLink ? [firstLink, ...remainingLinks] : remainingLinks;
				const avatar = draft.avatarFile
					? await uploadProfileAvatar(agent, draft.avatarFile)
					: loadedProfile?.avatar;
				record = {
					...loadedProfile,
					$type: "sh.tangled.actor.profile",
					bluesky: loadedProfile?.bluesky ?? false,
					avatar,
					description: draft.description.trim() || undefined,
					pronouns: draft.pronouns.trim() || undefined,
					links: links.length > 0 ? (links as ProfileRecord["links"]) : undefined
				};
			}

			const written = await putProfile(agent, record);
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			await awaitIndexedOrSaved(ctx, written);
			savedDraft = snapshot;
			if (browser) sessionStorage.setItem("tangled.onboarding.profile", agent.sub);
			return true;
		} catch (cause) {
			profileError =
				cause instanceof Error ? cause.message : "Could not save profile. Try again.";
			return false;
		} finally {
			savingProfile = false;
		}
	};

	const advance = async (to: number) => {
		if (step === 0 && to > 0 && !(await persistProfile(true))) return;
		go(to);
	};

	const next = async () => {
		if (step === LAST_STEP) {
			await leave();
			return;
		}
		await advance(step + 1);
	};

	const select = async (to: number) => {
		if (savingProfile || to === step) return;
		await advance(to);
	};

	const leave = async () => {
		// leaving from any step still owes the profile step its unsaved edits
		const hasDraft = savedDraft !== undefined || draftSnapshot(draft) !== emptyDraft;
		if (!(await persistProfile(hasDraft))) return;
		await goto(resolve("/"));
	};

	const addKey = async (name: string, key: string) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		const written = await createPubKey(agent, name, key);
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await awaitIndexedOrSaved(ctx, written);
		keys = [
			...keys,
			{
				rkey: written.rkey,
				name,
				fingerprint: (await sshFingerprint(key)) ?? undefined,
				createdAt: new Date().toISOString()
			}
		];
	};

	const removeKey = async (rkey: string) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		const { uri } = await deletePubKey(agent, rkey);
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await awaitDeletedRecord(ctx, uri);
		keys = keys.filter((key) => key.rkey !== rkey);
	};

	onDestroy(() => {
		if (draft.avatarPreview) URL.revokeObjectURL(draft.avatarPreview);
	});
</script>

<Meta noindex title="Welcome" />

<div class="flex min-h-screen w-full items-start justify-center px-md pt-5xl pb-2xl">
	<main class="w-full max-w-wide">
		<h1 class="mb-2xl flex place-content-center">
			<Logo wordmark class="h-10" />
		</h1>

		<ErrorAlert label={profileError} />

		<WelcomeCard
			steps={WELCOME_STEPS}
			{step}
			{furthest}
			{direction}
			{nextReady}
			nextLoading={savingProfile}
			onBack={() => go(step - 1)}
			onNext={() => void next()}
			onSelect={(index) => void select(index)}
		>
			{#snippet children(current)}
				{#if current === 0}
					<ProfileStep {draft} />
				{:else if current === 1}
					<SocialStep {people} {repos} onInteract={() => (socialTouched = true)} />
				{:else if current === 2}
					<KeysStep {keys} onAdd={addKey} onDelete={removeKey} />
				{:else}
					<FinishStep />
				{/if}
			{/snippet}
		</WelcomeCard>

		{#if step < LAST_STEP}
			<div class="mt-md flex justify-center">
				<Button
					variant="ghost"
					icon={X}
					loading={savingProfile}
					onclick={() => void leave()}
				>
					Skip for now
				</Button>
			</div>
		{/if}
	</main>
</div>
