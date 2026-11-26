import { ClientResponseError } from "@atcute/client";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import fc from "fast-check";
import { afterEach, expect, it, vi } from "vitest";
import type { RepoRecord } from "#lib/api/records.ts";
import { MANAGE_ACCOUNT_SCOPE } from "#lib/oauth-client-metadata.ts";

const owner = "did:plc:owner";
const did = "did:plc:repo";
const rkey = "vault";
const repo = {
	uri: `at://${did}/org.tangled.repo.manifest/self`,
	knot: "knot.test",
	rkey,
	private: true
};
const manifest: RepoRecord = {
	$type: "org.tangled.repo.manifest",
	declaration: { owner, name: "Vault" },
	createdAt: "2026-01-01T00:00:00Z" as RepoRecord["createdAt"],
	visibility: "private",
	contributionPolicy: "collaborators",
	description: "private since the first commit"
};
const declaration = {
	$type: "org.tangled.repo.declaration",
	repo: did,
	createdAt: manifest.createdAt
};
const declarationRef = {
	uri: `at://${owner}/org.tangled.repo.declaration/${rkey}`,
	cid: "bafydecl"
};
const manifestRef = { uri: repo.uri, cid: "bafymanifest" };
const blob = "the first version of the code";
const issue = "the first issue";
const actor = { sub: owner } as unknown as OAuthUserAgent;
const bobbin = "https://bobbin.test";
const controller = { sub: "did:plc:controller" } as unknown as OAuthUserAgent;
const member = { sub: "did:plc:member" } as unknown as OAuthUserAgent;
const authority = { ownerDid: owner, delegationDid: "did:web:tranquil.test" } as const;
const grant = { did: owner, grantedScopes: MANAGE_ACCOUNT_SCOPE };

const services = vi.hoisted(() => ({
	actAs: vi.fn(),
	listDelegatedAccounts: vi.fn(),
	pocketActors: new WeakMap<object, OAuthUserAgent>(),
	pdsRead: vi.fn(),
	pdsCreate: vi.fn(),
	pocketRead: vi.fn(),
	pocketDelete: vi.fn(),
	knotPut: vi.fn(),
	knotGet: vi.fn(),
	index: vi.fn(),
	bobbinRead: vi.fn(),
	knotOfRepoDid: vi.fn(),
	orgPdsDelegating: vi.fn(),
	orgServiceDid: vi.fn()
}));
vi.mock("./actAs.ts", () => ({
	agentActingAs: services.actAs,
	getOrCreateDelegatedSession: services.actAs
}));
vi.mock("./orgPds.ts", () => ({
	orgPdsSupportsDelegation: services.orgPdsDelegating,
	orgServiceDid: services.orgServiceDid
}));
vi.mock("./delegation.ts", () => ({ listDelegatedAccounts: services.listDelegatedAccounts }));
vi.mock("./client.ts", async (original) => {
	const client = await original<typeof import("./client.ts")>();
	return {
		...client,
		createAuthenticatedBobbinClient: (
			...args: Parameters<typeof client.createAuthenticatedBobbinClient>
		) => {
			const ctx = client.createAuthenticatedBobbinClient(...args);
			services.pocketActors.set(ctx, args[1]);
			return ctx;
		}
	};
});
vi.mock("./write.ts", () => ({ readRecord: services.pdsRead, createRecord: services.pdsCreate }));
vi.mock("./pocket.ts", () => ({
	readPocketRecord: services.pocketRead,
	deletePocketRecord: services.pocketDelete
}));
vi.mock("./cob.ts", () => ({ updateCob: services.knotPut, readCob: services.knotGet }));
vi.mock("./awaitRecord.ts", () => ({ awaitIndexedRecord: services.index }));
vi.mock("./repo.ts", async (original) => ({
	...(await original<typeof import("./repo.ts")>()),
	fetchRepoByName: services.bobbinRead
}));
vi.mock("#lib/auth.svelte.ts", () => ({
	getBrowserAuth: () => undefined,
	knotOfRepoDid: services.knotOfRepoDid
}));

const stages = [
	"actAs",
	"pdsRead",
	"pocketRead",
	"knotPut",
	"knotGet",
	"knotOfRepoDid",
	"pdsCreate",
	"index",
	"bobbinRead",
	"pocketDelete"
] as const;
type Stage = (typeof stages)[number];
type Failure = { stage: Stage; when: "before" | "after" };

const storage = (): Storage =>
	Object.create({
		setItem(this: Record<string, string>, key: string, value: string) {
			this[key] = value;
		},
		removeItem(this: Record<string, string>, key: string) {
			delete this[key];
		}
	});

afterEach(() => vi.unstubAllGlobals());

const other = { ...declaration, repo: "did:plc:other" };
const world = (collision = false) => {
	vi.stubGlobal("localStorage", storage());
	let body = manifest;
	let publicKnot = false;
	let stopBeforeFlip = false;
	let pocket: typeof declaration | null = {
		...declaration,
		note: "never send this"
	} as typeof declaration;
	let pds = collision ? other : null;
	let collideAtCreate = false;
	let claimed = false;
	let routeMisses = 0;
	let sawPublicRoute = false;
	const hasPublicRoute = () => claimed && pds?.repo === did && publicKnot && routeMisses === 0;
	let cut: Failure | undefined;
	const calls: Stage[] = [];
	const violations: string[] = [];
	const step = <T>(stage: Stage, effect: () => T) => {
		calls.push(stage);
		const fault = (when: Failure["when"]) => {
			if (cut?.stage === stage && cut.when === when) {
				cut = undefined;
				throw new Error(`${stage} ${when}: connection lost`);
			}
		};
		fault("before");
		const result = effect();
		fault("after");
		return result;
	};
	const checkActor = (agent: OAuthUserAgent | undefined, stage: Stage) => {
		if (agent !== actor) {
			violations.push(`${stage} used the wrong account`);
			throw new Error("wrong account");
		}
	};
	services.listDelegatedAccounts.mockImplementation(async (agent) => [
		agent === controller ? grant : { ...grant, grantedScopes: "atproto" }
	]);
	services.actAs.mockImplementation(async (agent, did) =>
		step("actAs", () => {
			if (agent !== controller || did !== owner) violations.push("wrong delegation");
			return actor;
		})
	);
	services.pdsRead.mockImplementation(async (agent) =>
		step("pdsRead", () => {
			checkActor(agent, "pdsRead");
			return pds && { value: pds, written: declarationRef };
		})
	);
	services.pocketRead.mockImplementation(async (ctx) =>
		step("pocketRead", () => {
			checkActor(services.pocketActors.get(ctx), "pocketRead");
			return pocket;
		})
	);
	services.knotPut.mockImplementation(async (agent, _target, _uri, edit) =>
		step("knotPut", () => {
			checkActor(agent, "knotPut");
			body = edit(body);
			if (stopBeforeFlip) {
				stopBeforeFlip = false;
				throw new Error("the manifest was written but the registry did not flip");
			}
			publicKnot = body.visibility === "public";
			return { ...manifestRef, value: body };
		})
	);
	services.knotGet.mockImplementation(async (_knot, _uri, signed) =>
		step("knotGet", () => {
			if (signed) violations.push("signed recovery proof");
			if (!publicKnot)
				throw new ClientResponseError({ status: 404, data: { error: "RepoNotFound" } });
			return { ...manifestRef, value: body };
		})
	);
	services.orgPdsDelegating.mockImplementation(async () => true);
	services.orgServiceDid.mockImplementation(async () => authority.delegationDid);
	services.knotOfRepoDid.mockImplementation(async () => step("knotOfRepoDid", () => repo.knot));
	services.pdsCreate.mockImplementation(async (agent, _collection, claim, slug) =>
		step("pdsCreate", () => {
			checkActor(agent, "pdsCreate");
			if (slug !== rkey) violations.push("wrong public name");
			if (!publicKnot) violations.push("claimed while private");
			if (collideAtCreate) pds = other;
			if (pds) throw new Error("the PDS refused to overwrite a declaration");
			pds = claim;
			return declarationRef;
		})
	);
	services.index.mockImplementation(async (_ctx, ref) =>
		step("index", () => {
			if (ref.uri === declarationRef.uri && pds?.repo === did) claimed = true;
		})
	);
	services.bobbinRead.mockImplementation(async () =>
		step("bobbinRead", () => {
			if (!hasPublicRoute()) {
				if (claimed && routeMisses > 0) routeMisses--;
				return null;
			}
			sawPublicRoute = true;
			return { uri: repo.uri, value: body };
		})
	);
	services.pocketDelete.mockImplementation(async (ctx) =>
		step("pocketDelete", () => {
			checkActor(services.pocketActors.get(ctx), "pocketDelete");
			if (!sawPublicRoute) violations.push("deleted before the public route was verified");
			pocket = null;
		})
	);
	const missing = { status: 404, error: "NotFound" };
	return {
		calls,
		violations,
		missing,
		delayPublicRoute: (misses: number) => (routeMisses = misses),
		collideAtCreate: () => (collideAtCreate = true),
		freeName: () => {
			collideAtCreate = false;
			pds = null;
		},
		fail: (failure?: Failure) => (cut = failure),
		published: () => publicKnot,
		stopBeforeFlip: () => (stopBeforeFlip = true),
		pocket: () => pocket,
		claim: () => pds,
		stranger: () => (hasPublicRoute() ? { status: 200, body, blob, issue } : missing)
	};
};

const api = await import("./repoPublication.ts");

const entryPoints = ["settings", "profile", "name"] as const;
type EntryPoint = (typeof entryPoints)[number];

const reopen = async (entry: EntryPoint, agent = actor) => {
	const context = agent === actor ? undefined : authority;
	if (entry === "settings") return api.publishRepo(agent, bobbin, repo, context);
	if (entry === "name") vi.stubGlobal("localStorage", storage());
	const names = entry === "name" ? [rkey] : api.pendingRepoPublications(owner);
	for (const slug of names) {
		const manifest = await api.findRepoPublication(agent, bobbin, slug, context);
		if (manifest) await api.resumeRepoPublication(agent, bobbin, slug, manifest.uri, context);
	}
};

const refusesMember = async (w: ReturnType<typeof world>) => {
	const before = [...w.calls];
	await expect(reopen("settings", member)).rejects.toThrow();
	await expect(api.findRepoPublication(member, bobbin, rkey, authority)).resolves.toBeNull();
	await expect(
		api.resumeRepoPublication(member, bobbin, rkey, repo.uri, authority)
	).rejects.toThrow();
	expect(w.calls).toEqual(before);
};

const finished = (w: ReturnType<typeof world>) => {
	expect(w.violations).toEqual([]);
	expect(w.stranger()).toEqual({
		status: 200,
		body: { ...manifest, visibility: "public", contributionPolicy: "anyone" },
		blob,
		issue
	});
	expect(w.claim()).toEqual(declaration);
	expect(w.pocket()).toBeNull();
	expect(api.pendingRepoPublications(owner)).toEqual([]);
};

it.each([
	{ owner: "personal", agent: actor, stages: stages.filter((stage) => stage !== "actAs") },
	{ owner: "organization", agent: controller, stages }
])(
	"keeps the $owner repo missing before confirmation and finishes an accepted publish after repeated outages",
	async ({ agent, stages }) => {
		const failure = fc.record({
			stage: fc.constantFrom(...stages),
			when: fc.constantFrom<Failure["when"]>("before", "after")
		});
		await fc.assert(
			fc.asyncProperty(
				fc.array(failure, { maxLength: 14 }),
				fc.constantFrom(...entryPoints),
				async (cuts, entry) => {
					const w = world();
					await reopen("profile", agent);
					await reopen("name", agent);
					expect(w.stranger()).toEqual(w.missing);
					expect(w.calls).not.toContain("knotPut");
					expect(w.calls).not.toContain("pdsCreate");
					for (const cut of cuts) {
						w.fail(cut);
						await reopen(w.published() ? entry : "settings", agent).catch(() => {});
						if (!w.published()) {
							expect(w.claim()).toBeNull();
							expect(w.stranger()).toEqual(w.missing);
						}
					}
					if (agent === controller) await refusesMember(w);
					if (!w.published()) {
						w.fail({ stage: "knotPut", when: "after" });
						await expect(reopen("settings", agent)).rejects.toThrow();
					}
					w.fail();
					await reopen(entry, agent);
					finished(w);
				}
			),
			{ numRuns: 200 }
		);
	}
);

it.each(
	stages
		.filter((stage) => stage !== "actAs")
		.flatMap((stage) => (["before", "after"] as const).map((when) => ({ stage, when })))
)("resumes after losing the connection $when $stage", async (cut) => {
	const w = world();
	const recoveryRead = cut.stage === "knotGet" || cut.stage === "knotOfRepoDid";
	if (recoveryRead) {
		w.fail({ stage: "knotPut", when: "after" });
		await expect(api.publishRepo(actor, bobbin, repo)).rejects.toThrow();
	}
	w.fail(cut);
	await expect(reopen(recoveryRead ? "profile" : "settings")).rejects.toThrow();
	await reopen(w.published() ? "profile" : "settings");
	finished(w);
});

it("refuses an existing public declaration before touching the knot", async () => {
	const w = world(true);
	await expect(api.publishRepo(actor, bobbin, repo)).rejects.toThrow(/already exists/);
	expect(w.claim()).toEqual(other);
	expect(w.calls).not.toContain("knotPut");
	expect(w.pocket()?.repo).toBe(did);
});

it("leaves a late name collision alone and lets the owner retry after clearing it", async () => {
	const w = world();
	w.collideAtCreate();
	await expect(api.publishRepo(actor, bobbin, repo)).rejects.toThrow(/already public/i);
	await expect(reopen("name")).rejects.toThrow(/already exists/);
	expect(w.claim()).toEqual(other);
	expect(w.pocket()?.repo).toBe(did);
	w.freeName();
	await reopen("name");
	finished(w);
});

it("does not resume from a Pocket declaration if the knot wrote its manifest but stayed private", async () => {
	const w = world();
	w.stopBeforeFlip();
	await expect(api.publishRepo(actor, bobbin, repo)).rejects.toThrow(/didn't confirm/);
	await reopen("profile");
	await reopen("name");
	expect(w.claim()).toBeNull();
	expect(w.stranger()).toEqual(w.missing);
	await reopen("settings");
	finished(w);
});

it("keeps waiting when indexed records do not yet route publicly by name", async () => {
	const w = world();
	w.delayPublicRoute(2);
	vi.useFakeTimers();
	try {
		await Promise.all([
			expect(api.publishRepo(actor, bobbin, repo)).resolves.toBeUndefined(),
			vi.advanceTimersByTimeAsync(30_000)
		]);
		finished(w);
	} finally {
		vi.useRealTimers();
	}
});

it("keeps the Pocket declaration when the route wait expires and resumes later", async () => {
	const w = world();
	w.delayPublicRoute(Infinity);
	vi.useFakeTimers();
	try {
		await Promise.all([
			expect(api.publishRepo(actor, bobbin, repo)).rejects.toThrow(/listing isn't ready/i),
			vi.advanceTimersByTimeAsync(30_000)
		]);
		expect(w.calls.filter((stage) => stage === "bobbinRead").length).toBeGreaterThan(1);
		expect(w.claim()).toEqual(declaration);
		expect(w.stranger()).toEqual(w.missing);
		expect(w.pocket()?.repo).toBe(did);
		expect(api.pendingRepoPublications(owner)).toEqual([rkey]);
		w.delayPublicRoute(0);
		await reopen("profile");
		finished(w);
	} finally {
		vi.useRealTimers();
	}
});

it("publishes an organization repo as the organization", async () => {
	const w = world();
	await reopen("settings", controller);
	finished(w);
});

it("refuses to publish or finish publishing as an organization member without owner scope", async () => {
	const w = world();
	await refusesMember(w);
	expect(w.stranger()).toEqual(w.missing);
	w.fail({ stage: "pdsCreate", when: "before" });
	await expect(reopen("settings", controller)).rejects.toThrow(/already public/);
	await refusesMember(w);
	expect(w.claim()).toBeNull();
	expect(w.pocket()?.repo).toBe(did);
});

it.each(["profile", "name"] as const)(
	"finishes an interrupted organization publication from %s",
	async (entry) => {
		const w = world();
		w.fail({ stage: "pdsCreate", when: "before" });
		await expect(reopen("settings", controller)).rejects.toThrow(/already public/);
		expect(api.pendingRepoPublications(owner)).toEqual([rkey]);
		expect(w.stranger()).toEqual(w.missing);
		await reopen(entry, controller);
		finished(w);
	}
);
