import { ClientResponseError } from "@atcute/client";
import { isDid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { hostForServiceDid, mintServiceAuth, serviceDidForHost } from "#lib/auth/agent.ts";
import { missingPermissions, type Permission } from "#lib/auth/scopes.ts";
import { jsonGet, jsonPost, serviceUrlFor, toResponseError } from "#lib/api/_request.ts";
import { serviceAudience } from "#lib/auth/services.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { nsidOf } from "#lib/api/syntax.ts";
import { mainSchema as createTaskSchema } from "#lib/api/lexicons/types/org/tangled/temp/migrator/createTask.ts";
import type * as Migrator from "#lib/api/lexicons/types/org/tangled/temp/migrator/defs.ts";
import { mainSchema as describeSourceSchema } from "#lib/api/lexicons/types/org/tangled/temp/migrator/describeSource.ts";
import type { $output as DescribeSourceOutput } from "#lib/api/lexicons/types/org/tangled/temp/migrator/describeSource.ts";
import { mainSchema as getTaskSchema } from "#lib/api/lexicons/types/org/tangled/temp/migrator/getTask.ts";
import { mainSchema as listTasksSchema } from "#lib/api/lexicons/types/org/tangled/temp/migrator/listTasks.ts";
import type { $output as ListTasksOutput } from "#lib/api/lexicons/types/org/tangled/temp/migrator/listTasks.ts";
import { mainSchema as retryJobSchema } from "#lib/api/lexicons/types/org/tangled/temp/migrator/retryJob.ts";
import { keepLeasesOn, leaseOnce } from "#lib/api/leases.ts";
import type { Fetch } from "#lib/fetch.ts";

const CREATE_TASK = nsidOf(createTaskSchema.nsid);
const GET_TASK = nsidOf(getTaskSchema.nsid);
const LIST_TASKS = nsidOf(listTasksSchema.nsid);
const RETRY_JOB = nsidOf(retryJobSchema.nsid);
const DESCRIBE_SOURCE = describeSourceSchema.nsid;

export const describeSourcePermission = (host: string): Permission | null => {
	const aud = serviceDidForHost(host);
	return isDid(aud)
		? { resource: "rpc", lxm: DESCRIBE_SOURCE, aud: serviceAudience("migrator", aud) }
		: null;
};

export const missingDescribeSourceScope = (
	agent: OAuthUserAgent,
	host: string
): readonly Permission[] => {
	const wanted = describeSourcePermission(host);
	return wanted === null ? [] : missingPermissions(agent.session.token.scope, [wanted]);
};

export type MigrationTask = Migrator.Task;
export type NewMigrationJob = Migrator.NewJob;
export type MigrationJobStatus =
	"authorization_required" | "cloning" | "completed" | "failed" | "importing" | "queued";

export class MigrationGrantRequired extends Error {
	readonly startUrl: string | null;
	constructor(startUrl: string | null) {
		super("Authorize the migrator to start migrating.");
		this.name = "MigrationGrantRequired";
		this.startUrl = startUrl;
	}
}

// migrator echoes return_to and appends oauth_error; round trips must not nest them
const transportParams = ["return_to", "oauth_error", "migrator"];

const withQuery = (pathname: string, params: URLSearchParams): string => {
	const query = params.toString();
	return query === "" ? pathname : `${pathname}?${query}`;
};

export const returnPathFrom = (location: { pathname: string; search: string }): string => {
	const params = new URLSearchParams(location.search);
	for (const key of transportParams) params.delete(key);
	return withQuery(location.pathname, params);
};

export const flowReturnPath = (location: { pathname: string; search: string }): string => {
	const params = new URLSearchParams(location.search);
	params.delete("github_error");
	return withQuery(location.pathname, params);
};

const currentReturnPath = (): string =>
	typeof window === "undefined"
		? ""
		: returnPathFrom({ pathname: window.location.pathname, search: window.location.search });

export const startUrlFrom = (
	host: string,
	did: string | undefined,
	returnTo = currentReturnPath()
): string | null =>
	did === undefined
		? null
		: `${serviceUrlFor(host)}/oauth/start?did=${encodeURIComponent(did)}` +
			(returnTo === "" ? "" : `&return_to=${encodeURIComponent(returnTo)}`);

const extractGrantError = (
	cause: unknown,
	host: string,
	did: string | undefined
): MigrationGrantRequired | null =>
	cause instanceof ClientResponseError &&
	(cause.status === 428 || cause.error === "GrantRequired")
		? new MigrationGrantRequired(startUrlFrom(host, did))
		: null;

interface CreateMigrationTaskOptions {
	signal?: AbortSignal;
	fetch?: Fetch;
}

const taskThroughBroker = async (
	agent: OAuthUserAgent,
	host: string,
	method: "createTask" | "retryJob",
	body: Record<string, unknown>,
	options?: CreateMigrationTaskOptions
): Promise<MigrationTask> => {
	const { signal, fetch: fetcher = globalThis.fetch } = options ?? {};
	const did = serviceDidForHost(host);
	const token = await mintServiceAuth(agent, {
		aud: serviceAudience("migrator", did),
		lxm: method === "retryJob" ? RETRY_JOB : CREATE_TASK,
		signal
	});
	const response = await fetcher(`/_internal/github/migrator/${method}`, {
		method: "POST",
		headers: {
			authorization: `Bearer ${token}`,
			"content-type": "application/json",
			accept: "application/json"
		},
		body: JSON.stringify(body),
		signal
	});
	if (!response.ok) {
		const err = await toResponseError(response);
		throw extractGrantError(err, host, agent.sub) ?? err;
	}
	const text = await response.text();
	return (text.length > 0 ? JSON.parse(text) : undefined) as MigrationTask;
};

export const createMigrationTask = async (
	agent: OAuthUserAgent,
	host: string,
	requestId: string,
	jobs: NewMigrationJob[],
	options?: CreateMigrationTaskOptions | AbortSignal
): Promise<MigrationTask> => {
	if (jobs.length === 0) throw new Error("a migration needs at least one repository");
	return taskThroughBroker(
		agent,
		host,
		"createTask",
		{ requestId, jobs },
		options instanceof AbortSignal ? { signal: options } : options
	);
};

const migratorClient = (agent: OAuthUserAgent, host: string) =>
	createBobbinClient({ serviceUrl: serviceUrlFor(host), agent, fixedService: "migrator" });

// don't proxy through the pds with migratorClient because task responses carry private repo names
const taskRequest = async (
	agent: OAuthUserAgent,
	host: string,
	lxm: ReturnType<typeof nsidOf>,
	signal?: AbortSignal
) => {
	const token = await mintServiceAuth(agent, {
		aud: serviceAudience("migrator", serviceDidForHost(host)),
		lxm,
		signal
	});
	return {
		ctx: createBobbinClient({ serviceUrl: serviceUrlFor(host) }),
		init: { headers: { authorization: `Bearer ${token}` }, signal }
	};
};

export const getMigrationTask = async (
	agent: OAuthUserAgent,
	host: string,
	taskId: string,
	signal?: AbortSignal
): Promise<MigrationTask> => {
	try {
		const { ctx, init } = await taskRequest(agent, host, GET_TASK, signal);
		return await jsonGet<MigrationTask>(ctx, GET_TASK, { taskId }, init);
	} catch (cause) {
		throw extractGrantError(cause, host, agent.sub) ?? cause;
	}
};

export const listMigrationTasks = async (
	agent: OAuthUserAgent,
	host: string,
	params?: { limit?: number },
	signal?: AbortSignal
): Promise<MigrationTask[]> => {
	try {
		const { ctx, init } = await taskRequest(agent, host, LIST_TASKS, signal);
		const out = await jsonGet<ListTasksOutput>(ctx, LIST_TASKS, params, init);
		return out.tasks;
	} catch (cause) {
		throw extractGrantError(cause, host, agent.sub) ?? cause;
	}
};

export const describeSource = async (
	agent: OAuthUserAgent,
	host: string,
	sourceUrl: string,
	signal?: AbortSignal
): Promise<DescribeSourceOutput> => {
	const ctx = migratorClient(agent, host);
	try {
		return await jsonGet<DescribeSourceOutput>(ctx, DESCRIBE_SOURCE, { sourceUrl }, { signal });
	} catch (cause) {
		throw extractGrantError(cause, host, agent.sub) ?? cause;
	}
};

export const retryMigrationJob = async (
	agent: OAuthUserAgent,
	host: string,
	input: { taskId: string; jobId: string },
	options?: { privateSource?: boolean; fetch?: Fetch; signal?: AbortSignal }
): Promise<MigrationTask> => {
	if (options?.privateSource) return taskThroughBroker(agent, host, "retryJob", input, options);
	try {
		const { ctx, init } = await taskRequest(agent, host, RETRY_JOB, options?.signal);
		return await jsonPost<MigrationTask>(ctx, RETRY_JOB, input, init);
	} catch (cause) {
		throw extractGrantError(cause, host, agent.sub) ?? cause;
	}
};

export const keepMigratedLeases = async (
	agent: OAuthUserAgent,
	jobs: MigrationTask["jobs"]
): Promise<void> => {
	const repos = jobs.flatMap((job) => {
		const knot = hostForServiceDid(job.knotDid);
		return job.visibility === "private" && job.status === "completed" && job.repoDid && knot
			? [{ repoDid: job.repoDid, knot, private: true }]
			: [];
	});
	for (const repo of repos) await leaseOnce(agent, repo);
	if (repos.length) keepLeasesOn(agent, repos);
};

// mirrors migrator isterminal; unrecognized status keeps poll alive
export const migrationRunning = (status: string): boolean =>
	!["completed", "failed", "authorization_required"].includes(status);

// jobs that failed on a scope the pds refused, from before the migrator stopped them as
// authorization_required, need a new grant too
export const grantRefused = (status: string | undefined, error?: string): boolean =>
	status === "authorization_required" || /ScopeMissingError|invalid_grant/.test(error ?? "");

export const migrationsInFlight = (tasks: MigrationTask[]): boolean =>
	tasks.some((task) => task.jobs.some((job) => migrationRunning(job.status)));

// only newest batch can wait on a grant; older batches are history
export const migratedRepoCount = (tasks: MigrationTask[]): number =>
	tasks.flatMap((task) => task.jobs).filter((job) => job.status === "completed").length;

export const migrationsUnfinished = (tasks: MigrationTask[]): boolean =>
	migrationsInFlight(tasks) ||
	(tasks[0]?.jobs.some((job) => job.status === "authorization_required") ?? false);
