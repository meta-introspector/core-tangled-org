<script module lang="ts">
	export const URL_IMPORT_DRAFT = "tangled.import.url";
</script>

<script lang="ts">
	import { page } from "$app/state";
	import { onDestroy, onMount } from "svelte";
	import ReloadIcon from "$icon/reload";
	import Identity from "$icon/identity";
	import type { Did } from "@atcute/lexicons/syntax";
	import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
	import { getAuth, type AgentOptions, type AuthAccount } from "#lib/auth.svelte.ts";
	import { importFromUrl, type StartedMigration } from "#lib/api/githubImport.ts";
	import { offeredKnots, requirePrivateRepos } from "#lib/api/knot.ts";
	import { authorizeMigratorAs } from "#lib/api/migratorGrant.ts";
	import {
		describeSource,
		missingDescribeSourceScope,
		getMigrationTask,
		migrationRunning,
		MigrationGrantRequired,
		returnPathFrom,
		keepMigratedLeases,
		type MigrationJobStatus
	} from "#lib/api/migrator.ts";
	import RepoConfig from "#lib/components/import/RepoConfig.svelte";
	import {
		chosenHost,
		NO_PRIVATE_KNOTS,
		OTHER_SERVICE
	} from "#lib/components/repo/ServicePicker.svelte";
	import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
	import { editSavedServices } from "#lib/api/preferences.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import type { Fetch } from "#lib/fetch.ts";

	export type UrlMigration = { private?: boolean } & (
		| { status: "idle" }
		| { status: "submitting" }
		| { status: "error"; error: string }
		| {
				status: "success";
				task: StartedMigration;
				jobStatus: MigrationJobStatus | string;
				jobError?: string;
				repoDid?: string;
		  }
	);

	interface Props {
		knots: readonly string[] | Promise<readonly string[]>;
		migratorUrl: string;
		canBePrivate?: boolean;
		fetcher?: Fetch;
		migration?: UrlMigration;
		owner?: AuthAccount;
		agentFor?: (did: Did, options?: AgentOptions) => Promise<OAuthUserAgent>;
	}

	const auth = getAuth();

	let {
		knots,
		migratorUrl,
		canBePrivate = false,
		fetcher = fetch,
		migration = $bindable<UrlMigration>({ status: "idle" }),
		owner,
		agentFor = (did, options) => auth.agentFor(did, options)
	}: Props = $props();

	let url = $state("");
	let urlName = $state("");
	let urlDescription = $state("");
	let knotChoice = $state("");
	let knotAddress = $state("");
	let rememberKnot = $state(true);
	let makePrivate = $state(false);
	const knotList = $derived(offeredKnots(knots, makePrivate));
	const privateDraftUnavailable = $derived(makePrivate && !canBePrivate);
	const urlKnot = $derived(chosenHost(knotChoice, knotAddress));
	let urlError = $state("");
	let needsSignIn = $state(false);
	let grantUrl = $state<string | null>(null);
	let running = $state(false);
	let fetched = $state(false);
	let defaultBranch = $state("");
	let destroyed = false;
	let taskOwnerDid: Did | undefined;

	$effect(() => {
		let current = true;
		void knotList.then((list) => {
			if (current && knotChoice !== OTHER_SERVICE && !list.includes(knotChoice))
				knotChoice = list[0] ?? "";
		});
		return () => {
			current = false;
		};
	});

	onMount(() => {
		const oauthError = page.url.searchParams.get("oauth_error");
		if (oauthError === "grant_failed")
			urlError = "Authorization didn't complete. Authorize the migrator to continue.";
		const raw = sessionStorage.getItem(URL_IMPORT_DRAFT);
		if (raw) {
			try {
				const stashed = JSON.parse(raw) as {
					url: string;
					name: string;
					description: string;
					knotChoice: string;
					knotAddress: string;
					rememberKnot?: boolean;
					private?: boolean;
					fetched?: boolean;
					defaultBranch?: string;
				};
				url = stashed.url;
				urlName = stashed.name;
				urlDescription = stashed.description;
				if (stashed.knotChoice) knotChoice = stashed.knotChoice;
				if (stashed.knotAddress) knotAddress = stashed.knotAddress;
				rememberKnot = stashed.rememberKnot ?? true;
				makePrivate = stashed.private ?? false;
				if (!privateDraftUnavailable) sessionStorage.removeItem(URL_IMPORT_DRAFT);
				fetched = stashed.fetched ?? Boolean(stashed.name);
				defaultBranch = stashed.defaultBranch ?? "";
			} catch {
				sessionStorage.removeItem(URL_IMPORT_DRAFT);
			}
		}
		const clean = returnPathFrom(page.url);
		if (clean !== page.url.pathname + page.url.search)
			history.replaceState(history.state, "", clean + page.url.hash);
	});

	onDestroy(() => {
		destroyed = true;
		if (pollTimer) clearTimeout(pollTimer);
	});

	const stashDraft = () => {
		sessionStorage.setItem(
			URL_IMPORT_DRAFT,
			JSON.stringify({
				url,
				name: urlName,
				description: urlDescription,
				knotChoice,
				knotAddress,
				rememberKnot,
				private: makePrivate,
				fetched,
				defaultBranch
			})
		);
	};

	const urlSource = (raw: string): string => {
		let parsed: URL;
		try {
			parsed = new URL(raw.trim());
		} catch {
			throw new Error("Enter a publicly reachable HTTPS Git URL.");
		}
		if (
			parsed.protocol !== "https:" ||
			parsed.username ||
			parsed.password ||
			parsed.hash ||
			parsed.search ||
			!parsed.hostname ||
			parsed.hostname === "localhost" ||
			parsed.hostname.includes(":") ||
			/^\d{1,3}(\.\d{1,3}){3}$/.test(parsed.hostname) ||
			(parsed.port !== "" && parsed.port !== "443")
		) {
			throw new Error(
				"Use a public HTTPS URL without credentials, query, fragment, or local address."
			);
		}
		return parsed.toString();
	};

	const messageOf = (cause: unknown): string =>
		cause instanceof Error ? cause.message : String(cause);

	const fetchDetails = async () => {
		try {
			const cloneUrl = urlSource(url);
			url = cloneUrl;
			running = true;
			urlError = "";
			grantUrl = null;
			const user = auth.currentUser;
			if (!user) throw new Error("Sign in to Tangled to import a repository.");
			const agent = await auth.agentFor(user.did);
			if (missingDescribeSourceScope(agent, migratorUrl).length > 0) {
				needsSignIn = true;
				return;
			}
			needsSignIn = false;
			const details = await describeSource(agent, migratorUrl, cloneUrl);
			urlName = details.name;
			defaultBranch = details.defaultBranch;
			fetched = true;
		} catch (cause) {
			fetched = false;
			defaultBranch = "";
			if (askForGrant(cause)) return;
			urlError = messageOf(cause);
		} finally {
			running = false;
		}
	};

	const askForGrant = (cause: unknown): boolean => {
		if (!(cause instanceof MigrationGrantRequired)) return false;
		grantUrl = cause.startUrl;
		urlError = cause.startUrl
			? "Authorize the migrator to import this repository."
			: "Unable to open the migrator's authorization page. Reload this page and try again.";
		migration = { status: "idle" };
		return true;
	};

	const grant = () => {
		if (!grantUrl) return;
		stashDraft();
		window.location.assign(grantUrl);
	};

	// existing sessions cannot widen scope without re-authenticating
	const signInAgain = async () => {
		const did = auth.currentDid;
		if (!did) return;
		stashDraft();
		await auth.signIn(did, location.pathname + location.search + location.hash);
	};

	const POLL_MIN_MS = 4_000;
	const POLL_MAX_MS = 60_000;
	let pollDelay = POLL_MIN_MS;
	let pollTimer: ReturnType<typeof setTimeout> | undefined;

	const refreshStatus = async () => {
		if (!taskOwnerDid || migration.status !== "success") return;
		const jobId = migration.task.jobId;
		try {
			const agent = await agentFor(taskOwnerDid, { relogin: false });
			const task = await getMigrationTask(agent, migratorUrl, migration.task.taskId);
			const job = task.jobs.find((j) => j.id === jobId) ?? task.jobs[0];
			if (!job || destroyed || migration.status !== "success") return;
			if (job.status === "completed") void keepMigratedLeases(agent, [job]);
			migration = {
				...migration,
				jobStatus: job.status,
				private: job.visibility === "private",
				...(job.error !== undefined ? { jobError: job.error } : {}),
				...(job.repoDid !== undefined ? { repoDid: job.repoDid } : {})
			};
			pollDelay = migrationRunning(job.status) ? pollDelay : POLL_MIN_MS;
		} catch {
			pollDelay = Math.min(pollDelay * 2, POLL_MAX_MS);
		}
	};

	const schedulePoll = () => {
		if (destroyed) return;
		if (pollTimer) clearTimeout(pollTimer);
		pollTimer = setTimeout(async () => {
			pollTimer = undefined;
			if (destroyed) return;
			await refreshStatus();
			if (
				!destroyed &&
				migration.status === "success" &&
				migrationRunning(migration.jobStatus)
			)
				schedulePoll();
		}, pollDelay);
	};

	const startImport = async (
		controllerDid: Did,
		into: AuthAccount,
		input: Parameters<typeof importFromUrl>[2]
	): Promise<StartedMigration> => {
		const agent = await agentFor(into.did);
		const run = () =>
			importFromUrl(agent, migratorUrl, input, { fetch: fetcher, bobbinUrl: auth.bobbinUrl });
		try {
			return await run();
		} catch (cause) {
			if (!(cause instanceof MigrationGrantRequired) || into.did === controllerDid)
				throw cause;
			await authorizeMigratorAs(await auth.agentFor(controllerDid), into.did, fetcher);
			return await run();
		}
	};

	const discardPrivateDraft = () => {
		sessionStorage.removeItem(URL_IMPORT_DRAFT);
		url = "";
		urlName = "";
		urlDescription = "";
		defaultBranch = "";
		makePrivate = false;
		fetched = false;
	};

	const importUrl = async () => {
		const user = auth.currentUser;
		if (!user || running || privateDraftUnavailable || migration.status === "success") return;
		const into = owner ?? { did: user.did, handle: user.handle, addedAt: 0 };
		try {
			const cloneUrl = urlSource(url);
			const name =
				urlName.trim() ||
				new URL(cloneUrl).pathname.split("/").filter(Boolean).at(-1) ||
				"";
			if (!urlKnot) throw new Error("Select a knot.");
			running = true;
			urlError = "";
			grantUrl = null;
			const hidden = makePrivate;
			migration = { status: "submitting", private: hidden };
			if (hidden) await requirePrivateRepos(urlKnot);
			if (knotChoice === OTHER_SERVICE && rememberKnot) {
				const agent = await auth.agentFor(user.did);
				const knot = urlKnot;
				await editSavedServices(
					createAuthenticatedBobbinClient(auth, agent),
					"knots",
					(hosts) => (hosts.includes(knot) ? hosts : [...hosts, knot])
				);
			}
			const task = await startImport(user.did, into, {
				sourceUrl: cloneUrl,
				name,
				description: urlDescription.trim() || undefined,
				knot: urlKnot,
				visibility: hidden ? "private" : "public",
				ownerDid: into.did,
				ownerHandle: into.handle
			});
			taskOwnerDid = into.did;
			migration = { status: "success", task, jobStatus: "queued", private: hidden };
			pollDelay = POLL_MIN_MS;
			schedulePoll();
		} catch (cause) {
			if (askForGrant(cause)) return;
			urlError = messageOf(cause);
			migration = { status: "error", error: urlError, private: makePrivate };
		} finally {
			running = false;
		}
	};
</script>

<div class="flex flex-col items-start gap-xs sm:flex-row sm:items-end">
	<Field label="Git repository URL" class="w-full min-w-0 flex-1">
		{#snippet children({ id })}
			<Input
				{id}
				bind:value={url}
				disabled={running || migration.status === "success"}
				placeholder="https://example.com/repository.git"
			/>
		{/snippet}
	</Field>
	<Button
		icon={ReloadIcon}
		disabled={running || !url || migration.status === "success"}
		onclick={fetchDetails}
	>
		Fetch repository details
	</Button>
</div>
<p class="mt-xs typography-paragraph-small text-foreground-muted">
	Use a publicly reachable HTTPS clone URL without credentials.
	{#if fetched && defaultBranch}
		Default branch on the remote: <span
			data-testid="remoteBranchNotice"
			data-branch={defaultBranch}
			class="text-foreground font-medium">{defaultBranch}</span
		>
	{/if}
</p>
<ErrorAlert label={urlError} class="mt-xs" />
{#if grantUrl}
	<div class="mt-xs">
		<Button data-testid="authorizeMigrator" size="small" icon={Identity} onclick={grant}
			>Authorize the migrator</Button
		>
	</div>
{/if}
{#if needsSignIn}
	<div class="mt-xs flex flex-wrap items-center gap-xs">
		<Button size="small" onclick={() => void signInAgain()}>Sign in again</Button>
		<span class="typography-paragraph-small text-foreground-muted">
			Fetching details needs the migrator's grant, which this session does not carry yet.
		</span>
	</div>
{/if}
<div class="mt-md rounded-md border border-border-default p-md">
	<RepoConfig
		name={urlName}
		description={urlDescription}
		knots={knotList}
		emptyKnots={makePrivate ? NO_PRIVATE_KNOTS : undefined}
		bind:knotChoice
		bind:knotAddress
		bind:rememberKnot
		onName={(v) => (urlName = v)}
		onDescription={(v) => (urlDescription = v)}
		disabled={!fetched || running || migration.status === "success"}
	/>
	<div class="mt-md flex flex-wrap items-center gap-sm">
		{#if canBePrivate}
			<Toggle
				bind:checked={makePrivate}
				disabled={!fetched || running || migration.status === "success"}>Private</Toggle
			>
		{:else if privateDraftUnavailable}
			<p class="typography-paragraph-small text-foreground-muted">
				This draft is unavailable. You can discard it and start again.
			</p>
			<Button onclick={discardPrivateDraft}>Discard draft</Button>
		{/if}
		<Button
			variant="primary"
			class="ml-auto"
			disabled={running ||
				privateDraftUnavailable ||
				!fetched ||
				!url ||
				!urlName ||
				!urlKnot ||
				migration.status === "success"}
			onclick={importUrl}
		>
			Migrate repository
		</Button>
	</div>
</div>
