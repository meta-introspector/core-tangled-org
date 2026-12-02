import { page } from "$app/state";
import { untrack } from "svelte";
import { SvelteSet } from "svelte/reactivity";
import { isDid, type Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getAuth, type AuthAccount, type CurrentUser } from "#lib/auth.svelte.ts";
import { offeredKnots } from "#lib/api/knot.ts";
import { authorizeMigratorAs } from "#lib/api/migratorGrant.ts";
import { createMigrationOwners } from "#lib/components/import/migrationOwners.svelte.ts";
import { serviceDidForHost } from "#lib/auth/agent.ts";
import { validateRepoName } from "#lib/api/repoCreate.ts";
import { githubErrorMessage, type GitHubAccount, type GitHubRepo } from "#lib/github.ts";
import { flowReturnPath, returnPathFrom, startUrlFrom } from "#lib/api/migrator.ts";
import { hasGrantEvidence } from "#lib/components/import/grantEvidence.ts";
import {
	findRepoCollisions,
	fetchGitHubAccount,
	invalidateGitHubAccount,
	importGitHubRepos,
	githubImportVisibility,
	type ImportVisibility
} from "#lib/api/githubImport.ts";
import {
	getMigrationTask,
	keepMigratedLeases,
	retryMigrationJob,
	grantRefused,
	listMigrationTasks,
	migrationRunning,
	MigrationGrantRequired,
	type MigrationJobStatus,
	type MigrationTask
} from "#lib/api/migrator.ts";
import type { MigrationItem } from "#lib/components/import/MigrationStep.svelte";
import { migrationRows } from "#lib/components/import/migrationRows.ts";
import { createJobMatcher } from "#lib/components/import/jobMatcher.ts";
import type { Fetch } from "#lib/fetch.ts";

type Migration =
	| { status: "idle" }
	| { status: "submitting" }
	| { status: "error"; error: string }
	| {
			status: "success";
			task: { taskId: string; name: string };
			jobId?: string;
			jobStatus: MigrationJobStatus | string;
			jobError?: string;
			repoDid?: string;
			private?: boolean;
	  };

export type Draft = {
	selected: boolean;
	name: string;
	description: string;
	knot: string;
	visibility: ImportVisibility;
	rkey?: string;
	migration: Migration;
};

type Stash = (Pick<Draft, "name" | "description" | "knot"> & {
	id: number;
	visibility?: ImportVisibility;
})[];

interface GitHubImporterOptions {
	knots: () => readonly string[] | Promise<readonly string[]>;
	canBePrivate: () => boolean;
	migratorUrl: () => string;
	fetcher?: () => Fetch | undefined;
	delegationDid?: () => string | undefined;
}

type MigrationJob = MigrationTask["jobs"][number];

type GrantLatch = Pick<Storage, "getItem" | "setItem" | "removeItem"> | null;

const MAX_JOBS_PER_TASK = 50;
const POLL_MIN_MS = 4_000;
const POLL_MAX_MS = 60_000;

const STASH_KEY = "tangled.import.github";
const GRANT_KEY = "tangled.import.github.grant_confirmed";
const OWNER_KEY = "tangled.import.github.owner";
const TRANSPORT_PARAMS = ["return_to", "oauth_error", "migrator"] as const;

const messageOf = (cause: unknown): string =>
	cause instanceof Error ? cause.message : String(cause);

// undefined leaves the draft's knot alone
export const draftKnot = (
	draft: Pick<Draft, "knot" | "visibility" | "migration">,
	defaultKnot: string,
	privateKnots: readonly string[] | undefined
): string | undefined => {
	if (draft.visibility === "public") return draft.knot || defaultKnot || undefined;
	if (!privateKnots || draft.migration.status !== "idle") return undefined;
	return privateKnots.includes(draft.knot) ? draft.knot : (privateKnots[0] ?? "");
};

export const resolveKnotOptions = async (
	knots: readonly string[] | Promise<readonly string[]>
): Promise<readonly string[]> => {
	if (Array.isArray(knots)) return knots;
	return await knots;
};

export const isMigratable = (m: Migration | undefined): boolean =>
	!m ||
	m.status === "idle" ||
	m.status === "error" ||
	(m.status === "success" &&
		(m.jobStatus === "failed" || m.jobStatus === "authorization_required"));

export const createRunGuard = () => {
	let current = 0;
	return {
		begin: (): number => ++current,
		owns: (token: number): boolean => token === current
	};
};

// the migrator's callback is the only proof the grant was completed, and the app strips the
// parameter it arrives with, so it is remembered here until the account is disconnected
export const createRememberedGrant = (storage: GrantLatch, key: string) => ({
	restore: (): boolean => storage?.getItem(key) === "true",
	confirm: (): void => {
		try {
			storage?.setItem(key, "true");
		} catch {}
	},
	clear: (): void => {
		try {
			storage?.removeItem(key);
		} catch {}
	}
});

export const taskStatusPatches = (
	task: MigrationTask,
	repos: readonly { id: number; name: string }[],
	drafts: Record<number, Draft>
): [number, Migration][] => {
	const match = createJobMatcher(repos, drafts);
	return task.jobs.flatMap((job): [number, Migration][] => {
		const repo = match(job);
		const current = repo ? drafts[repo.id]?.migration : undefined;
		if (!repo || current?.status !== "success" || current.task.taskId !== task.id) return [];
		return [
			[
				repo.id,
				{
					...current,
					jobId: job.id,
					jobStatus: job.status,
					private: job.visibility === "private",
					jobError: job.error,
					repoDid: job.repoDid
				}
			]
		];
	});
};

export const createGitHubImporter = (options: GitHubImporterOptions) => {
	const auth = getAuth();
	const user = $derived(auth.currentUser);

	let account = $state<GitHubAccount | null>(null);
	let accountLoading = $state(false);
	let drafts = $state<Record<number, Draft>>({});
	const expanded = new SvelteSet<number>();
	let errorMessage = $state("");
	let fetchedKnots = $state<readonly string[]>([]);
	const grantedDids = new SvelteSet<Did>();
	let loadedTasks = $state<MigrationTask[]>([]);
	let grantAsked = $state(false);
	let grantedNowDid = $state<Did | null>(null);
	let running = $state(false);
	let sessionTaskCreated = $state(false);
	let authorizing = $state(false);
	let orgGrantError = $state<{ did: Did; message: string } | null>(null);
	const ownership = createMigrationOwners(() => options.delegationDid?.());

	let accountDid: string | undefined;
	let taskOwnerDid: Did | undefined;
	let taskListed = false;
	let consumedTransport = false;
	let destroyed = false;
	let generation = 0;
	let pollDelay = POLL_MIN_MS;
	let restoredFromStash = false;
	let stash: Stash | undefined;
	let statusTimer: ReturnType<typeof setTimeout> | undefined;

	const grantLatch = (did: Did) =>
		createRememberedGrant(
			typeof sessionStorage === "undefined" ? null : sessionStorage,
			`${GRANT_KEY}:${did}`
		);
	const runGuard = createRunGuard();

	const loadKnots = async (): Promise<readonly string[]> => {
		const knots = await resolveKnotOptions(options.knots());
		fetchedKnots = knots;
		return knots;
	};

	$effect(() => {
		const knots = options.knots();
		if (Array.isArray(knots)) return;
		void Promise.resolve(knots).then((res) => {
			fetchedKnots = res;
		});
	});

	const knotOptions = $derived(
		Array.isArray(options.knots()) ? (options.knots() as readonly string[]) : fetchedKnots
	);
	const defaultKnot = $derived(knotOptions[0] ?? "");
	let privateKnotOptions = $state<readonly string[]>();

	$effect(() => {
		const knots = knotOptions;
		let current = true;
		privateKnotOptions = undefined;
		if (options.canBePrivate())
			void offeredKnots(knots, true).then((able) => {
				if (current) privateKnotOptions = able;
			});
		return () => {
			current = false;
		};
	});

	$effect(() => {
		for (const [id, draft] of Object.entries(drafts)) {
			const knot = draftKnot(draft, defaultKnot, privateKnotOptions);
			if (knot !== undefined && knot !== draft.knot) updateDraft(Number(id), { knot });
		}
	});

	const owners = $derived(ownership.owners);
	const target = $derived(ownership.target);
	const grantConfirmed = $derived(
		!!target && (grantedDids.has(target.did) || grantLatch(target.did).restore())
	);
	const grantedNow = $derived(!!target && grantedNowDid === target.did);
	const targetIsOrg = $derived(ownership.targetIsOrg);
	const listsTasks = $derived(
		!!target &&
			(!targetIsOrg ||
				ownership.organizations.some(
					(org) => org.did === target.did && org.role === "owner"
				))
	);
	const targetMoved = (did: Did): boolean => target?.did !== did;
	const agentForTarget = ownership.agentFor;

	const repos = $derived(account?.repos ?? []);
	const selectableRepos = $derived(
		options.canBePrivate() ? repos : repos.filter((repo) => !repo.private)
	);
	const selected = $derived(
		selectableRepos.filter(
			(repo) =>
				drafts[repo.id]?.selected &&
				(options.canBePrivate() || drafts[repo.id]?.visibility === "public")
		)
	);
	const disabled = $derived(running || !user);

	const migratable = $derived(
		selected.filter((repo) => isMigratable(drafts[repo.id]?.migration))
	);
	const migrationItems = $derived<MigrationItem[]>(migrationRows(loadedTasks, drafts));

	const anyRunning = $derived(
		running ||
			migrationItems.some((item) => {
				const m = item.migration;
				return (
					m.status === "submitting" ||
					(m.status === "success" &&
						m.jobStatus !== undefined &&
						migrationRunning(m.jobStatus))
				);
			})
	);
	const anyFailed = $derived(
		migrationItems.some((item) => {
			const m = item.migration;
			return m.status === "error" || (m.status === "success" && m.jobStatus !== "completed");
		})
	);

	// a grant made on this visit outranks the failures of jobs that ran before it
	const grantNeeded = $derived(
		grantAsked ||
			(!grantedNow &&
				migrationItems.some(
					(item) =>
						item.migration.status === "success" &&
						grantRefused(item.migration.jobStatus, item.migration.jobError)
				))
	);

	const authorized = $derived(
		!grantNeeded &&
			hasGrantEvidence({
				granted: grantConfirmed,
				url: page.url,
				tasks: loadedTasks,
				sessionCreated: sessionTaskCreated
			})
	);

	const connectUrl = $derived(
		`/_internal/github/connect?return_to=${encodeURIComponent(flowReturnPath(page.url))}`
	);
	const connectError = $derived(githubErrorMessage(page.url.searchParams.get("github_error")));

	const repoRkey = (name: string): string => {
		try {
			return validateRepoName(name).toLowerCase();
		} catch {
			return name.toLowerCase();
		}
	};

	const freshDraft = (repo: GitHubRepo, fallbackKnot = defaultKnot): Draft => ({
		selected: false,
		name: repo.name,
		description: repo.description ? Array.from(repo.description).slice(0, 140).join("") : "",
		knot: fallbackKnot || defaultKnot,
		visibility: githubImportVisibility(repo),
		rkey: repoRkey(repo.name),
		migration: { status: "idle" }
	});

	const updateDraft = (id: number, patch: Partial<Draft>) => {
		const next = { ...patch };
		if (patch.name !== undefined && patch.rkey === undefined) next.rkey = repoRkey(patch.name);
		if (patch.visibility !== undefined) {
			const repo = repos.find((repo) => repo.id === id);
			if (repo) next.visibility = githubImportVisibility(repo, patch.visibility);
		}
		drafts[id] = { ...drafts[id], ...next };
	};

	const migrationFromJob = (
		task: MigrationTask,
		job: MigrationJob | undefined,
		taskName: string
	): Migration => ({
		status: "success",
		task: { taskId: task.id, name: taskName },
		jobId: job?.id,
		jobStatus: job?.status ?? "queued",
		jobError: job?.error,
		repoDid: job?.repoDid,
		private: job?.visibility === "private"
	});

	const syncTasksToDrafts = (tasks: MigrationTask[]) => {
		const match = createJobMatcher(repos, drafts);
		for (const task of tasks) {
			for (const job of task.jobs) {
				const repo = match(job);
				if (repo && drafts[repo.id]?.migration.status === "idle") {
					updateDraft(repo.id, { migration: migrationFromJob(task, job, job.name) });
				}
			}
		}
	};

	const adoptSubmittedJob = (task: MigrationTask, repo: GitHubRepo) => {
		const draft = drafts[repo.id];
		const wanted = [draft.name.toLowerCase(), (draft.rkey ?? draft.name).toLowerCase()];
		const job = task.jobs.find((j) => wanted.includes(j.name.toLowerCase())) ?? task.jobs[0];
		updateDraft(repo.id, {
			selected: false,
			migration: migrationFromJob(task, job, draft.name)
		});
	};

	const draftsFor = (nextRepos: GitHubRepo[], knot: string) =>
		Object.fromEntries(
			nextRepos.map((repo) => {
				const draft = drafts[repo.id];
				return [
					repo.id,
					draft
						? { ...draft, visibility: githubImportVisibility(repo, draft.visibility) }
						: freshDraft(repo, knot)
				];
			})
		);

	// the migrator round trip reloads the page, so the rows picked before the redirect are restored
	// once, then forgotten
	const restoreStashedPicks = (
		next: Record<number, Draft>,
		nextRepos: GitHubRepo[]
	): Record<number, Draft> => {
		if (!stash || restoredFromStash) return next;
		restoredFromStash = true;
		const reposById = Object.fromEntries(nextRepos.map((repo) => [repo.id, repo]));
		for (const picked of stash) {
			const draft = next[picked.id];
			const repo = reposById[picked.id];
			if (!repo || draft?.migration.status !== "idle") continue;
			const visibility = githubImportVisibility(repo, picked.visibility ?? draft.visibility);
			if (!options.canBePrivate() && visibility === "private") continue;
			next[picked.id] = {
				...draft,
				selected: true,
				name: picked.name,
				description: picked.description,
				knot: picked.knot,
				visibility
			};
		}
		return next;
	};

	const resetDrafts = (nextRepos: GitHubRepo[], initialKnot?: string) => {
		drafts = restoreStashedPicks(draftsFor(nextRepos, initialKnot || defaultKnot), nextRepos);
		syncTasksToDrafts(loadedTasks);
	};

	const select = (id: number, checked: boolean) => {
		if (running) return;
		updateDraft(id, { selected: checked });
	};

	const toggleExpand = (id: number) => {
		if (expanded.has(id)) expanded.delete(id);
		else expanded.add(id);
	};

	const collidingNames = (names: string[]): string[] =>
		[...findRepoCollisions(names).values()]
			.filter((collision) => collision.hasCollision)
			.map((collision) => collision.canonical);

	const validateSelections = (picked: GitHubRepo[]) => {
		for (const repo of picked) {
			const draft = drafts[repo.id];
			if (!draft.knot) throw new Error(`Choose a knot for ${repo.name}.`);
			if (!isDid(serviceDidForHost(draft.knot)))
				throw new Error(`Choose a valid knot for ${repo.name}.`);
			try {
				validateRepoName(draft.name);
			} catch (cause) {
				throw new Error(`${repo.name}: ${messageOf(cause)}`, { cause });
			}
		}
		const collisions = collidingNames(picked.map((repo) => drafts[repo.id].name));
		if (collisions.length)
			throw new Error(
				`These repositories would get the same name: ${collisions.join(", ")}. Rename one of them, then migrate.`
			);
	};

	// teardown and account switches both bump the generation, so a run holding an old version can
	// stop early
	const stale = (version: number): boolean => destroyed || generation !== version;
	const superseded = (version: number, ownerDid: string): boolean =>
		stale(version) || auth.currentUser?.did !== ownerDid;

	const assertOwner = (ownerDid: string, version: number) => {
		if (generation !== version || auth.currentUser?.did !== ownerDid)
			throw new Error("The active account changed. Try again.");
	};

	const failMigrations = (repos: GitHubRepo[], message: string) => {
		for (const repo of repos)
			updateDraft(repo.id, { migration: { status: "error", error: message } });
	};

	const loadTasks = async (ownerDid: Did, version: number) => {
		const moved = () => stale(version) || targetMoved(ownerDid);
		try {
			const agent = await agentForTarget(ownerDid, { relogin: false });
			if (moved()) return;
			const tasks = await listMigrationTasks(agent, options.migratorUrl(), { limit: 20 });
			if (moved()) return;
			loadedTasks = tasks;
			syncTasksToDrafts(tasks);
			if (tasks.some((task) => task.jobs.some((job) => migrationRunning(job.status)))) {
				scheduleStatusPoll();
			}
		} catch {
			// the migrator may want authorization, or be down for a moment
		}
	};

	const loadAccount = async (ownerDid: string, version: number) => {
		accountLoading = true;
		try {
			const [next, knots] = await Promise.all([
				fetchGitHubAccount(options.fetcher?.()),
				loadKnots()
			]);
			if (superseded(version, ownerDid) || !next) return;
			assertOwner(ownerDid, version);
			account = next;
			resetDrafts(next.repos, knots[0] ?? "");
		} catch (cause) {
			if (generation === version) errorMessage = messageOf(cause);
		} finally {
			if (generation === version) accountLoading = false;
		}
	};

	$effect(() => {
		const did = auth.currentUser?.did;
		if (did === accountDid) return;
		// the first settlement is not an account switch, so a confirmed grant survives it
		const switched = accountDid !== undefined && did !== accountDid;
		accountDid = did;
		const version = ++generation;
		if (switched) {
			account = null;
			drafts = {};
			loadedTasks = [];
			running = false;
			expanded.clear();
			grantedDids.clear();
			sessionTaskCreated = false;
			grantAsked = false;
			grantedNowDid = null;
		}
		if (did) void loadAccount(did, version);
	});

	$effect(() => {
		const did = target?.did;
		const listed = listsTasks;
		if (did === taskOwnerDid && listed === taskListed) return;
		const switched = taskOwnerDid !== undefined && did !== taskOwnerDid;
		taskOwnerDid = did;
		taskListed = listed;
		untrack(() => {
			if (switched) {
				loadedTasks = [];
				sessionTaskCreated = false;
				grantAsked = false;
				for (const id of Object.keys(drafts))
					updateDraft(Number(id), { migration: { status: "idle" } });
			}
			if (did && listed) void loadTasks(did, generation);
		});
	});

	const readStashedPicks = () => {
		const owner = sessionStorage.getItem(OWNER_KEY);
		sessionStorage.removeItem(OWNER_KEY);
		if (owner && isDid(owner)) ownership.select(owner);
		const raw = sessionStorage.getItem(STASH_KEY);
		if (!raw) return;
		sessionStorage.removeItem(STASH_KEY);
		try {
			stash = JSON.parse(raw) as Stash;
		} catch {}
	};

	const confirmGrant = (did: Did) => {
		grantedDids.add(did);
		grantedNowDid = did;
		grantAsked = false;
		grantLatch(did).confirm();
	};

	const settleGrantLatch = (oauthError: string | null) => {
		const did = ownership.selected ?? auth.currentUser?.did;
		if (!did) return;
		if (oauthError) grantLatch(did).clear();
		else if (page.url.searchParams.get("migrator") === "granted") confirmGrant(did);
	};

	const stripTransportParams = (params: Pick<URLSearchParams, "has">) => {
		if (!TRANSPORT_PARAMS.some((name) => params.has(name))) return;
		// sveltekit's replaceState does nothing while the page is still starting up, so the
		// browser's own is used; nothing reads these parameters off page.url after this point
		history.replaceState(history.state, "", returnPathFrom(page.url));
	};

	$effect(() => {
		if (consumedTransport) return;
		consumedTransport = true;
		const oauthError = page.url.searchParams.get("oauth_error");
		if (oauthError === "grant_failed")
			errorMessage = "Authorization didn't complete. Authorize the migrator to continue.";
		readStashedPicks();
		settleGrantLatch(oauthError);
		stripTransportParams(page.url.searchParams);
	});

	$effect(() => {
		return () => {
			destroyed = true;
			generation++;
			if (statusTimer) clearTimeout(statusTimer);
		};
	});

	const disconnect = async () => {
		if (running) return;
		try {
			const fetchFn = options.fetcher?.() ?? fetch;
			const response = await fetchFn("/_internal/github", { method: "DELETE" });
			if (!response.ok) throw new Error("Unable to disconnect GitHub. Try again.");
			invalidateGitHubAccount(options.fetcher?.());
			for (const owner of owners) grantLatch(owner.did).clear();
			grantedDids.clear();
			generation++;
			account = null;
			errorMessage = "";
		} catch (cause) {
			errorMessage = messageOf(cause);
		}
	};

	const stashSelections = (picked: GitHubRepo[]) => {
		const payload: Stash = picked.map((repo) => {
			const draft = drafts[repo.id];
			return {
				id: repo.id,
				name: draft.name,
				description: draft.description,
				knot: draft.knot,
				visibility: draft.visibility
			};
		});
		sessionStorage.setItem(STASH_KEY, JSON.stringify(payload));
		if (target) sessionStorage.setItem(OWNER_KEY, target.did);
	};

	const redirectToGrant = (startUrl: string | null, picked: GitHubRepo[]) => {
		if (!startUrl) {
			const error =
				"Unable to open the migrator's authorization page. Reload this page and try again.";
			errorMessage = error;
			failMigrations(picked, error);
			return;
		}
		stashSelections(picked);
		window.location.assign(startUrl);
	};

	// a refused grant only asks: the picks go back to being selected, and authorize() takes them
	// along to the migrator once the user says so
	const askForGrant = (startUrl: string | null, picked: GitHubRepo[]) => {
		if (!startUrl) {
			redirectToGrant(startUrl, picked);
			return;
		}
		for (const repo of picked)
			updateDraft(repo.id, { selected: true, migration: { status: "idle" } });
		grantAsked = true;
	};

	const authorizeOrg = async (controllerDid: Did, orgDid: Did) => {
		const version = generation;
		authorizing = true;
		orgGrantError = null;
		try {
			const controller = await auth.agentFor(controllerDid);
			await authorizeMigratorAs(controller, orgDid, options.fetcher?.());
			if (!stale(version)) confirmGrant(orgDid);
		} catch (cause) {
			if (!stale(version)) orgGrantError = { did: orgDid, message: messageOf(cause) };
		} finally {
			authorizing = false;
		}
	};

	const orgGrantFailure = $derived(
		targetIsOrg && orgGrantError?.did === target?.did ? orgGrantError.message : null
	);

	$effect(() => {
		if (!targetIsOrg || !target || !user) return;
		if (authorizing || running || orgGrantFailure !== null) return;
		if (grantConfirmed && !grantNeeded) return;
		const controllerDid = user.did;
		const orgDid = target.did;
		untrack(() => void authorizeOrg(controllerDid, orgDid));
	});

	const authorize = () => {
		if (running || authorizing) return;
		const did = target?.did;
		if (!did || !user) {
			errorMessage = "Sign in to Tangled to authorize the migrator.";
			return;
		}
		if (targetIsOrg) {
			void authorizeOrg(user.did, did);
			return;
		}
		redirectToGrant(startUrlFrom(options.migratorUrl(), did), migratable);
	};

	const markSubmitting = (picked: GitHubRepo[]) => {
		for (const repo of picked) updateDraft(repo.id, { migration: { status: "submitting" } });
	};

	const migrationInputs = (picked: GitHubRepo[], owner: AuthAccount) =>
		picked.map((repo) => ({
			ownerDid: owner.did,
			ownerHandle: owner.handle,
			knot: drafts[repo.id].knot,
			repo,
			name: drafts[repo.id].name,
			description: drafts[repo.id].description,
			visibility: drafts[repo.id].visibility
		}));

	// the migrator takes at most MAX_JOBS_PER_TASK repos per task, so picks go out in batches
	const submitBatch = async (
		agent: OAuthUserAgent,
		owner: CurrentUser,
		into: AuthAccount,
		version: number,
		publicOrigin: string,
		picked: GitHubRepo[],
		inputs: ReturnType<typeof migrationInputs>,
		start: number
	): Promise<"submitted" | "failed" | "stale" | "grant"> => {
		const batch = picked.slice(start, start + MAX_JOBS_PER_TASK);
		try {
			const task = await importGitHubRepos(
				agent,
				options.migratorUrl(),
				publicOrigin,
				inputs.slice(start, start + MAX_JOBS_PER_TASK),
				{ fetch: options.fetcher?.(), bobbinUrl: auth.bobbinUrl }
			);
			assertOwner(owner.did, version);
			if (targetMoved(into.did))
				throw new Error("The account to migrate into changed. Try again.");
			sessionTaskCreated = true;
			loadedTasks = [task, ...loadedTasks.filter((t) => t.id !== task.id)];
			for (const repo of batch) adoptSubmittedJob(task, repo);
			void keepMigratedLeases(agent, task.jobs);
			return "submitted";
		} catch (cause) {
			if (superseded(version, owner.did)) return "stale";
			if (cause instanceof MigrationGrantRequired) {
				askForGrant(cause.startUrl, picked.slice(start));
				return "grant";
			}
			failMigrations(batch, messageOf(cause));
			errorMessage = messageOf(cause);
			return "failed";
		}
	};

	const runQueue = async (picked: GitHubRepo[]) => {
		if (!account || !user || !target || running || !picked.length) return;
		const runToken = runGuard.begin();
		const owner = { ...user };
		const into = { ...target };
		const version = generation;
		const publicOrigin = account.publicOrigin;
		try {
			validateSelections(picked);
			running = true;
			errorMessage = "";
			grantAsked = false;
			const agent = await agentForTarget(into.did);
			assertOwner(owner.did, version);
			markSubmitting(picked);
			const inputs = migrationInputs(picked, into);
			for (let start = 0; start < inputs.length; start += MAX_JOBS_PER_TASK) {
				const outcome = await submitBatch(
					agent,
					owner,
					into,
					version,
					publicOrigin,
					picked,
					inputs,
					start
				);
				if (outcome === "failed") break;
				if (outcome !== "submitted") return;
			}
			pollDelay = POLL_MIN_MS;
			scheduleStatusPoll();
		} catch (cause) {
			if (superseded(version, owner.did)) return;
			if (cause instanceof MigrationGrantRequired) {
				askForGrant(cause.startUrl, picked);
				return;
			}
			failMigrations(picked, messageOf(cause));
			errorMessage = messageOf(cause);
		} finally {
			if (runGuard.owns(runToken)) running = false;
			if (generation === version) scheduleStatusPoll();
		}
	};

	const migrate = () => void runQueue([...migratable]);

	const retry = async (item: MigrationItem) => {
		const taskId = item.migration.task?.taskId;
		const jobId = item.migration.jobId;
		if (!user || !target || running) return;
		if (!taskId || !jobId) {
			const repo = createJobMatcher(repos, drafts)({ name: item.name });
			if (repo) await runQueue([repo]);
			return;
		}
		const job = loadedTasks
			.find((task) => task.id === taskId)
			?.jobs.find((job) => job.id === jobId);
		if (!job) return;
		const version = generation;
		const into = target.did;
		const moved = () => stale(version) || targetMoved(into);
		const runToken = runGuard.begin();
		running = true;
		errorMessage = "";
		try {
			const agent = await agentForTarget(into);
			if (moved()) return;
			const task = await retryMigrationJob(
				agent,
				options.migratorUrl(),
				{ taskId, jobId },
				{
					privateSource: job.private,
					fetch: options.fetcher?.()
				}
			);
			if (moved()) return;
			applyTaskStatus(task);
			pollDelay = POLL_MIN_MS;
		} catch (cause) {
			if (moved()) return;
			if (cause instanceof MigrationGrantRequired) grantAsked = true;
			else errorMessage = messageOf(cause);
		} finally {
			if (runGuard.owns(runToken)) running = false;
			if (!moved()) scheduleStatusPoll();
		}
	};

	const runningTasks = () =>
		loadedTasks.filter((task) => task.jobs.some((job) => migrationRunning(job.status)));

	const applyTaskStatus = (task: MigrationTask) => {
		loadedTasks = loadedTasks.map((t) => (t.id === task.id ? task : t));
		for (const [id, migration] of taskStatusPatches(task, repos, drafts)) {
			updateDraft(id, { migration });
		}
	};

	const refreshStatuses = async () => {
		const owner = target;
		if (!owner || running || destroyed) return;
		const version = generation;
		const watched = runningTasks();
		if (!watched.length) return;

		let agent: OAuthUserAgent;
		try {
			agent = await agentForTarget(owner.did, { relogin: false });
		} catch {
			return;
		}
		if (targetMoved(owner.did)) return;

		let reached = 0;
		let changed = false;
		for (const previous of watched) {
			if (stale(version) || targetMoved(owner.did)) return;
			try {
				const task = await getMigrationTask(agent, options.migratorUrl(), previous.id);
				if (stale(version) || targetMoved(owner.did)) return;
				const completed = new SvelteSet(
					previous.jobs.filter((job) => job.status === "completed").map((job) => job.id)
				);
				void keepMigratedLeases(
					agent,
					task.jobs.filter((job) => !completed.has(job.id))
				);
				changed ||= task.jobs.some((job, i) => job.status !== previous.jobs[i]?.status);
				reached++;
				applyTaskStatus(task);
			} catch {}
		}

		pollDelay =
			reached < watched.length || !changed
				? Math.min(pollDelay * 2, POLL_MAX_MS)
				: POLL_MIN_MS;
	};

	const scheduleStatusPoll = () => {
		if (destroyed) return;
		if (statusTimer) clearTimeout(statusTimer);
		statusTimer = setTimeout(async () => {
			statusTimer = undefined;
			if (destroyed) return;
			await refreshStatuses();
			if (!destroyed && runningTasks().length) scheduleStatusPoll();
		}, pollDelay);
	};

	return {
		get account() {
			return account;
		},
		get accountLoading() {
			return accountLoading;
		},
		get errorMessage() {
			return errorMessage;
		},
		set errorMessage(v: string) {
			errorMessage = v;
		},
		get disabled() {
			return disabled;
		},
		get submitting() {
			return running;
		},
		get connectUrl() {
			return connectUrl;
		},
		get connectError() {
			return connectError;
		},
		get userHandle() {
			return target?.handle;
		},
		get owners() {
			return owners;
		},
		get targetDid() {
			return target?.did ?? "";
		},
		set targetDid(did: string) {
			if (!running && !authorizing && isDid(did)) ownership.select(did);
		},
		get authorized() {
			return authorized;
		},
		get grantNeeded() {
			return grantNeeded;
		},
		get authorizing() {
			return authorizing;
		},
		get autoAuthorizes() {
			return targetIsOrg;
		},
		get orgGrantFailure() {
			return orgGrantFailure;
		},
		authorize,
		disconnect,

		get repos() {
			return selectableRepos;
		},
		get drafts() {
			return drafts;
		},
		get expanded() {
			return expanded;
		},
		get knotOptions() {
			return knotOptions;
		},
		get privateKnotOptions() {
			return privateKnotOptions;
		},
		get migratable() {
			return migratable;
		},
		get migrationItems() {
			return migrationItems;
		},
		get anyRunning() {
			return anyRunning;
		},
		get anyFailed() {
			return anyFailed;
		},

		updateDraft,
		select,
		toggleExpand,
		migrate,
		retry
	};
};
