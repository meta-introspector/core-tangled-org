<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { browser } from "$app/env";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { onDestroy, untrack } from "svelte";
	import { page } from "$app/state";
	import type { ResolvedPathname } from "$app/types";
	import Cross from "$icon/cross";
	import Github from "$icon/github";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import {
		ClientResponseError,
		createAuthenticatedBobbinClient,
		createBobbinClient
	} from "#lib/api/client.ts";
	import { fetchGitHubAccount, importGitHubProfile } from "#lib/api/githubImport.ts";
	import {
		listMigrationTasks,
		migratedRepoCount,
		migrationsUnfinished
	} from "#lib/api/migrator.ts";
	import {
		createProfile,
		hasProfile,
		PROFILE_COLLECTION,
		putProfile,
		readProfile,
		uploadProfileAvatar
	} from "#lib/api/profile.ts";
	import { completeOnboarding, startOnboarding } from "#lib/api/preferences.ts";
	import { LINK_SLOTS, normalizeProfileLink } from "#lib/api/profileSettings.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import {
		createPubKey,
		deletePubKey,
		ensureNewSshKey,
		isSshPublicKey,
		sshFingerprint
	} from "#lib/api/settings.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Logo from "#lib/components/ui/Logo.svelte";
	import EmailsStep from "#lib/components/welcome/EmailsStep.svelte";
	import FinishStep from "#lib/components/welcome/FinishStep.svelte";
	import KeysStep, { type WelcomeKey } from "#lib/components/welcome/KeysStep.svelte";
	import ProfileStep, { type ProfileDraft } from "#lib/components/welcome/ProfileStep.svelte";
	import SocialStep from "#lib/components/welcome/SocialStep.svelte";
	import WelcomeCard from "#lib/components/welcome/WelcomeCard.svelte";
	import { LAST_STEP, WELCOME_STEPS, WELCOME_TOTAL } from "#lib/components/welcome/steps.ts";
	import {
		markOnboardingDone,
		markProfileImported,
		profileImported,
		rememberNudge
	} from "#lib/auth/onboarding.ts";
	import { bumpAvatar } from "#lib/avatar.ts";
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
	let profileError = $state<string>();
	let websiteFailure = $state<{ website: string; message: string }>();
	const websiteError = $derived(
		websiteFailure?.website === draft.website ? websiteFailure.message : undefined
	);
	let githubImport = $state<"idle" | "connecting" | "importing" | "done">("idle");
	let githubStage = $state<string>();
	let githubError = $state<string>();
	let socialTouched = $state(
		people.some((person) => person.viewerFollowRkey) ||
			repos.some((repo) => repo.viewerStarRkey)
	);
	const profileComplete = $derived(
		(draft.avatarFile !== null || Boolean(loadedProfile?.avatar)) &&
			[draft.description, draft.pronouns, draft.website].every((value) => value.trim() !== "")
	);
	const nextReady = $derived(
		[profileComplete, true, socialTouched, keys.length > 0, true][step] ?? false
	);

	const draftSnapshot = (value: ProfileDraft) => ({
		description: value.description.trim(),
		pronouns: value.pronouns.trim(),
		website: value.website.trim(),
		avatar:
			value.avatarFile &&
			JSON.stringify([
				value.avatarFile.name,
				value.avatarFile.size,
				value.avatarFile.lastModified
			])
	});
	const initialDraft = untrack(() => draftSnapshot(draft));
	const emptyDraft = JSON.stringify(
		draftSnapshot({
			description: "",
			pronouns: "",
			website: "",
			avatarFile: null
		})
	);
	let savedDraft: ReturnType<typeof draftSnapshot> | undefined;

	const go = (to: number) => {
		if (to < 0 || to >= WELCOME_TOTAL || savingProfile) return;
		direction = to > step ? 1 : -1;
		step = to;
		furthest = Math.max(furthest, to);
	};

	const persistProfile = async (saveDraft: boolean): Promise<boolean> => {
		const agent = auth.agent;
		const passed = () => {
			if (agent) markOnboardingDone(agent.sub);
			return true;
		};
		const snapshot = draftSnapshot(draft);
		if (saveDraft && JSON.stringify(snapshot) === JSON.stringify(savedDraft)) return passed();
		if (!saveDraft && (profileExists || savedDraft !== undefined)) return passed();

		const previous = savedDraft ?? initialDraft;
		const websiteChanged = snapshot.website !== previous.website;
		let firstLink: ReturnType<typeof normalizeProfileLink>;
		if (saveDraft && websiteChanged) {
			try {
				firstLink = normalizeProfileLink(draft.website);
				websiteFailure = undefined;
			} catch (cause) {
				websiteFailure = {
					website: draft.website,
					message: cause instanceof Error ? cause.message : String(cause)
				};
				go(0);
				return false;
			}
		}

		if (!agent) {
			profileError = "Your session is still loading. Try again.";
			return false;
		}

		savingProfile = true;
		profileError = undefined;
		try {
			let written;
			if (!saveDraft) {
				try {
					written = await createProfile(agent, { $type: PROFILE_COLLECTION });
				} catch (cause) {
					// pds implementations don't agree on the error for a duplicate rkey
					if (cause instanceof ClientResponseError && (await hasProfile(agent)))
						return passed();
					throw cause;
				}
			} else {
				const avatarFile = snapshot.avatar !== previous.avatar ? draft.avatarFile : null;
				const current = await readProfile(agent);
				if (current && !current.written)
					throw new Error("Could not verify your profile revision. Try again.");
				const base = current?.value;
				const record: ProfileRecord = { ...base, $type: PROFILE_COLLECTION };
				// only write fields the user changed, the form starts blank until bobbin indexes the profile
				if (snapshot.description !== previous.description)
					record.description = snapshot.description || undefined;
				if (snapshot.pronouns !== previous.pronouns)
					record.pronouns = snapshot.pronouns || undefined;
				if (websiteChanged) {
					const remainingLinks = base?.links?.slice(previous.website ? 1 : 0) ?? [];
					const links = firstLink ? [firstLink, ...remainingLinks] : remainingLinks;
					if (links.length > LINK_SLOTS) {
						throw new Error(
							"Your profile already has five links. You can edit them in settings."
						);
					}
					record.links = links.length > 0 ? (links as ProfileRecord["links"]) : undefined;
				}
				if (avatarFile) record.avatar = await uploadProfileAvatar(agent, avatarFile);
				written = current?.written
					? await putProfile(agent, record, current.written.cid)
					: await createProfile(agent, record);
				if (avatarFile) bumpAvatar(agent.sub);
			}
			savedDraft = snapshot;
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			await awaitIndexedOrSaved(ctx, written);
			return passed();
		} catch (cause) {
			// record was written to pds; appview indexing lag must not block onboarding
			if (
				savedDraft === snapshot &&
				cause instanceof Error &&
				cause.cause instanceof ClientResponseError
			)
				return passed();
			profileError =
				cause instanceof TypeError
					? "Could not reach the server to save your profile. Check your connection and try again."
					: cause instanceof Error
						? cause.message
						: "Could not save profile. Try again.";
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

	const commitProfileDraft = async (): Promise<boolean> => {
		const hasDraft =
			savedDraft !== undefined || JSON.stringify(draftSnapshot(draft)) !== emptyDraft;
		return persistProfile(hasDraft);
	};

	const importFromGitHub = async () => {
		const agent = auth.agent;
		if (!agent || githubImport === "importing") return;
		githubImport = "importing";
		githubError = undefined;
		try {
			githubStage = "Fetching profile";
			const account = await fetchGitHubAccount(fetch);
			if (!account) {
				githubError = "Connect your GitHub account first.";
				githubImport = "idle";
				return;
			}
			const picture = await fetch("/_internal/github/avatar").catch(() => null);
			if (picture?.ok) {
				const blob = await picture.blob();
				draft.avatarFile = new File([blob], "github-avatar", { type: blob.type });
				if (draft.avatarPreview) URL.revokeObjectURL(draft.avatarPreview);
				draft.avatarPreview = URL.createObjectURL(blob);
			}
			if (account.bio?.trim()) draft.description = account.bio.trim();
			if (account.blog?.trim()) draft.website = account.blog.trim();

			const endpoints = { deliberiUrl: data.publicConfig?.deliberiUrl ?? "", fetch };
			const failures: string[] = [];

			githubStage = "Registering emails";
			failures.push(
				...(
					await importGitHubProfile(agent, endpoints, account, {
						avatar: false,
						keys: false,
						email: true
					})
				).errors
			);

			githubStage = "Importing keys";
			const result = await importGitHubProfile(agent, endpoints, account, {
				avatar: false,
				keys: true,
				email: false
			});
			failures.push(...result.errors);
			githubError = failures[0];
			// imported keys taken from write result to avoid lagging appview index race
			const added = await Promise.all(
				result.keys.map(async ({ rkey, name, key }) => ({
					rkey,
					name,
					fingerprint: (await sshFingerprint(key)) ?? undefined,
					createdAt: new Date().toISOString()
				}))
			);
			keys = [...keys, ...added];
			githubImport = result.errors.length === 0 ? "done" : "idle";
			if (githubImport === "done") markProfileImported(agent.sub);
		} catch (cause) {
			githubError = cause instanceof Error ? cause.message : "Could not import from GitHub.";
			githubImport = "idle";
		} finally {
			githubStage = undefined;
		}
	};

	const connectWithGitHub = async () => {
		if (githubImport !== "idle") return;
		githubImport = "connecting";
		const committed = await commitProfileDraft().catch(() => false);
		if (!committed) {
			githubImport = "idle";
			return;
		}
		const returnTo = encodeURIComponent("/welcome?github=import");
		window.location.assign(`${resolve("_internal/github/connect")}?return_to=${returnTo}`);
	};

	const leave = async (destination: "/" | "/repo/migrate" = "/") => {
		if (!(await commitProfileDraft())) return;
		await goto(resolve(destination));
	};

	const addKey = async (name: string, key: string) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		if (!isSshPublicKey(key)) throw new Error("That isn't an SSH public key.");
		const fingerprint = await ensureNewSshKey(
			key,
			keys.map((existing) => existing.fingerprint)
		);
		const written = await createPubKey(agent, name, key);
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await awaitIndexedOrSaved(ctx, written);
		keys = [
			...keys,
			{
				rkey: written.rkey,
				name,
				fingerprint: fingerprint ?? undefined,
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

	const pocket = () => {
		const agent = auth.agent;
		return agent ? createAuthenticatedBobbinClient(auth, agent) : null;
	};

	let onboardingStarted = false;
	$effect(() => {
		const ctx = pocket();
		if (!ctx || profileExists || onboardingStarted) return;
		onboardingStarted = true;
		const did = auth.currentDid;
		void startOnboarding(ctx).then(
			(state) => rememberNudge(did, state),
			() => {
				onboardingStarted = false;
			}
		);
	});

	let onboardingCompleted = false;
	$effect(() => {
		const ctx = pocket();
		if (!ctx || step !== LAST_STEP || onboardingCompleted) return;
		onboardingCompleted = true;
		const did = auth.currentDid;
		void completeOnboarding(ctx).then(
			(state) => rememberNudge(did, state),
			() => {
				onboardingCompleted = false;
			}
		);
	});

	onDestroy(() => {
		if (draft.avatarPreview) URL.revokeObjectURL(draft.avatarPreview);
	});

	let importingFor = $state<string>();
	$effect(() => {
		const agent = auth.agent;
		if (!browser || page.url.searchParams.get("github") !== "import" || !agent) return;
		if (importingFor === agent.sub) return;
		importingFor = agent.sub;
		goto(resolve("welcome"), { shallow: true, replace: true });
		void importFromGitHub();
	});

	$effect(() => {
		const agent = auth.agent;
		if (agent && profileImported(agent.sub)) githubImport = "done";
	});

	let resumeChecked = false;
	let unfinishedMigration = $state(false);
	let migrated = $state(0);
	$effect(() => {
		const agent = auth.agent;
		const migratorUrl = data.publicConfig?.migratorUrl;
		if (!browser || resumeChecked) return;
		if (auth.agentPending || agent === null || migratorUrl === undefined) return;
		resumeChecked = true;
		void listMigrationTasks(agent, migratorUrl)
			.then((tasks) => {
				if (migrationsUnfinished(tasks)) unfinishedMigration = true;
				migrated = migratedRepoCount(tasks);
			}) // migrator failure must not block onboarding
			.catch(() => undefined);
	});
</script>

<Meta noindex title="Welcome" />

<div class="flex min-h-screen w-full items-start justify-center px-md pt-5xl pb-2xl">
	<main class="w-full max-w-wide">
		<h1 class="mb-2xl flex place-content-center">
			<Logo wordmark class="h-10" />
		</h1>

		{#if unfinishedMigration}
			<div
				class="mb-6 flex items-center justify-between gap-3 rounded-md border border-border-default bg-background-inset p-4 typography-paragraph-small"
			>
				<p class="text-foreground-muted">
					You have an unfinished repository migration from GitHub.
				</p>
				<a
					href={`${resolve("repo/migrate")}#migrations` as ResolvedPathname}
					class="hover:text-foreground-strong shrink-0 font-medium text-foreground-default underline"
				>
					View migration
				</a>
			</div>
		{/if}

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
			{#snippet start()}
				<Button
					icon={githubImport === "connecting" || githubImport === "importing"
						? Spinner
						: Github}
					disabled={githubImport !== "idle"}
					onclick={() => void connectWithGitHub()}
				>
					{githubImport === "done"
						? "Migrated from GitHub"
						: githubStage
							? `${githubStage}…`
							: "Migrate from GitHub"}
				</Button>
			{/snippet}
			{#snippet children(current)}
				{#if current === 0}
					<ProfileStep {draft} {websiteError} />
				{:else if current === 1}
					<EmailsStep />
				{:else if current === 2}
					<SocialStep {people} {repos} onInteract={() => (socialTouched = true)} />
				{:else if current === 3}
					<KeysStep {keys} onAdd={addKey} onDelete={removeKey} />
				{:else}
					<FinishStep {migrated} />
				{/if}
			{/snippet}
		</WelcomeCard>

		{#if profileError || githubError}
			<div class="mt-4 flex flex-col gap-3">
				<ErrorAlert label={profileError} />
				<ErrorAlert label={githubError} />
			</div>
		{/if}

		{#if step < LAST_STEP}
			<div class="mt-md flex justify-center">
				<Button
					variant="ghost"
					icon={Cross}
					loading={savingProfile}
					onclick={() => void leave()}
				>
					Skip for now
				</Button>
			</div>
		{/if}
	</main>
</div>
