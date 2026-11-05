<script lang="ts">
	import { page } from "$app/state";
	import { onDestroy } from "svelte";
	import { goto } from "$app/navigation";
	import type { ResolvedPathname } from "$app/types";
	import RefreshCw from "$icon/refresh-cw";
	import UserKey from "$icon/user-key";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { importFromUrl, type StartedMigration } from "#lib/api/githubImport.ts";
	import {
		describeSource,
		missingDescribeSourceScope,
		getMigrationTask,
		migrationRunning,
		MigrationGrantRequired,
		type MigrationJobStatus
	} from "#lib/api/migrator.ts";
	import RepoConfig from "#lib/components/import/RepoConfig.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import type { Fetch } from "#lib/fetch.ts";

	export type UrlMigration =
		| { status: "idle" }
		| { status: "submitting" }
		| { status: "error"; error: string }
		| {
				status: "success";
				task: StartedMigration;
				jobStatus: MigrationJobStatus | string;
				jobError?: string;
				repoDid?: string;
		  };

	interface Props {
		knots: readonly string[] | Promise<readonly string[]>;
		migratorUrl: string;
		fetcher?: Fetch;
		migration?: UrlMigration;
	}

	let {
		knots,
		migratorUrl,
		fetcher = fetch,
		migration = $bindable<UrlMigration>({ status: "idle" })
	}: Props = $props();

	const auth = getAuth();
	let asyncKnots = $state<readonly string[]>([]);
	$effect(() => {
		if (!Array.isArray(knots)) {
			void Promise.resolve(knots).then((res) => {
				asyncKnots = res;
			});
		}
	});
	const resolvedKnots = $derived(Array.isArray(knots) ? knots : asyncKnots);
	let url = $state("");
	let urlName = $state("");
	let urlDescription = $state("");
	let urlKnot = $state("");
	let urlError = $state("");
	let needsSignIn = $state(false);
	let grantUrl = $state<string | null>(null);
	let running = $state(false);
	let fetched = $state(false);
	let defaultBranch = $state("");
	let destroyed = false;
	let stashKey = "tangled.import.url";
	let restoredFromStash = false;

	$effect(() => {
		if (!urlKnot && resolvedKnots[0]) urlKnot = resolvedKnots[0];
	});

	$effect(() => {
		if (restoredFromStash) return;
		const oauthError = page.url.searchParams.get("oauth_error");
		if (oauthError === "grant_failed")
			urlError = "Authorization didn't complete. Authorize the migrator to continue.";
		const raw = sessionStorage.getItem(stashKey);
		if (raw) {
			sessionStorage.removeItem(stashKey);
			try {
				const stashed = JSON.parse(raw) as {
					url: string;
					name: string;
					description: string;
					knot: string;
				};
				url = stashed.url;
				urlName = stashed.name;
				urlDescription = stashed.description;
				if (stashed.knot) urlKnot = stashed.knot;
				fetched = true;
			} catch {}
		}
		const hasTransportParams = ["return_to", "oauth_error", "migrator"].some((p) =>
			page.url.searchParams.has(p)
		);
		if (hasTransportParams) {
			const clean = new URL(page.url.href);
			for (const p of ["return_to", "oauth_error", "migrator"]) clean.searchParams.delete(p);
			goto(`${clean.pathname}${clean.search}${clean.hash}` as ResolvedPathname, {
				shallow: true,
				replace: true
			});
		}
	});

	onDestroy(() => {
		destroyed = true;
		if (pollTimer) clearTimeout(pollTimer);
	});

	const stashDraft = () => {
		sessionStorage.setItem(
			stashKey,
			JSON.stringify({ url, name: urlName, description: urlDescription, knot: urlKnot })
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
				stashDraft();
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
		await auth.signIn(did, location.pathname + location.search + location.hash);
	};

	const POLL_MIN_MS = 4_000;
	const POLL_MAX_MS = 60_000;
	let pollDelay = POLL_MIN_MS;
	let pollTimer: ReturnType<typeof setTimeout> | undefined;

	const refreshStatus = async () => {
		const user = auth.currentUser;
		if (!user || migration.status !== "success") return;
		const jobId = migration.task.jobId;
		try {
			const agent = await auth.agentFor(user.did, { relogin: false });
			const task = await getMigrationTask(agent, migratorUrl, migration.task.taskId);
			const job = task.jobs.find((j) => j.id === jobId) ?? task.jobs[0];
			if (!job || migration.status !== "success") return;
			migration = {
				...migration,
				jobStatus: job.status,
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

	const importUrl = async () => {
		const user = auth.currentUser;
		if (!user || running || migration.status === "success") return;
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
			migration = { status: "submitting" };
			const agent = await auth.agentFor(user.did);
			const task = await importFromUrl(
				agent,
				migratorUrl,
				{
					sourceUrl: cloneUrl,
					name,
					description: urlDescription.trim() || undefined,
					knot: urlKnot,
					ownerDid: user.did,
					ownerHandle: user.handle
				},
				{ fetch: fetcher, bobbinUrl: auth.bobbinUrl }
			);
			migration = { status: "success", task, jobStatus: "queued" };
			pollDelay = POLL_MIN_MS;
			schedulePoll();
		} catch (cause) {
			if (askForGrant(cause)) return;
			urlError = messageOf(cause);
			migration = { status: "error", error: urlError };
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
		icon={RefreshCw}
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
		<Button data-testid="authorizeMigrator" size="small" icon={UserKey} onclick={grant}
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
		knots={[...resolvedKnots]}
		knot={urlKnot}
		onName={(v) => (urlName = v)}
		onDescription={(v) => (urlDescription = v)}
		onKnot={(v) => (urlKnot = v)}
		disabled={!fetched || running || migration.status === "success"}
	/>
	<div class="mt-md flex justify-end">
		<Button
			variant="primary"
			disabled={running ||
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
