<script lang="ts">
	import { browser } from "$app/environment";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { onDestroy, untrack } from "svelte";
	import X from "$icon/x";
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
	import { LAST_STEP, WELCOME_TOTAL } from "$lib/components/welcome/steps";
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
	let direction = $state(1);
	let savingProfile = $state(false);
	let profileWritten = $state(false);
	let profileError = $state<string>();

	const profileFilled = $derived(
		draft.avatarFile !== null ||
			[draft.description, draft.pronouns, draft.website].some((value) => value.trim() !== "")
	);
	const nextReady = $derived(step === 0 ? profileFilled : true);

	const go = (to: number) => {
		if (to < 0 || to >= WELCOME_TOTAL || savingProfile) return;
		direction = to > step ? 1 : -1;
		step = to;
	};

	const persistProfile = async (saveDraft: boolean): Promise<boolean> => {
		if (profileWritten || (!saveDraft && profileExists)) return true;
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

			await putProfile(agent, record);
			profileWritten = true;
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

	const next = async () => {
		if (step === 0 && !(await persistProfile(true))) return;
		if (step === LAST_STEP) {
			await leave();
			return;
		}
		go(step + 1);
	};

	const leave = async () => {
		if (!(await persistProfile(false))) return;
		await goto(resolve("/"));
	};

	const addKey = async (name: string, key: string) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		const rkey = await createPubKey(agent, name, key);
		keys = [
			...keys,
			{
				rkey,
				name,
				fingerprint: (await sshFingerprint(key)) ?? undefined,
				createdAt: new Date().toISOString()
			}
		];
	};

	const removeKey = async (rkey: string) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		await deletePubKey(agent, rkey);
		keys = keys.filter((key) => key.rkey !== rkey);
	};

	onDestroy(() => {
		if (draft.avatarPreview) URL.revokeObjectURL(draft.avatarPreview);
	});
</script>

<svelte:head>
	<title>Welcome &middot; Tangled</title>
</svelte:head>

<div class="flex min-h-screen w-full items-start justify-center px-4 pt-16 pb-8">
	<main class="w-full max-w-3xl">
		<h1 class="mb-4 flex place-content-center">
			<Logo wordmark class="h-10" />
		</h1>

		<ErrorAlert label={profileError} />

		<WelcomeCard
			{step}
			{direction}
			{nextReady}
			nextLoading={savingProfile}
			onBack={() => go(step - 1)}
			onNext={() => void next()}
		>
			{#snippet children(current)}
				{#if current === 0}
					<ProfileStep {draft} />
				{:else if current === 1}
					<SocialStep {people} {repos} />
				{:else if current === 2}
					<KeysStep {keys} onAdd={addKey} onDelete={removeKey} />
				{:else}
					<FinishStep />
				{/if}
			{/snippet}
		</WelcomeCard>

		{#if step < LAST_STEP}
			<div class="mt-4 flex justify-center">
				<Button
					variant="ghost"
					icon={X}
					loading={savingProfile}
					onclick={() => void leave()}
				>
					Skip onboarding
				</Button>
			</div>
		{/if}
	</main>
</div>
