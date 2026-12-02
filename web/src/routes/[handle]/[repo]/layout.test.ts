import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { lookups } from "#lib/api/lookupCache.ts";
import { REPO_OVERVIEW } from "#lib/api/repoIndex.ts";
import type { Fetch } from "#lib/fetch.ts";
import { load } from "./+layout.server.ts";

const OWNER_DID = "did:plc:epbi6paber3mxm7237xkwvj5";
const OWNER_HANDLE = "opensocial.group";
const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
const VIEWER_DID = "did:plc:friend";
const FOSTER_HOST = "foster.test";
const NSID = "org.tangled.temp.repo.getRepoView";

const fixture = {
	owner: { did: OWNER_DID, handle: OWNER_HANDLE },
	repo: {
		uri: `at://${REPO_DID}/org.tangled.repo.manifest/self`,
		value: {
			$type: "org.tangled.repo.manifest",
			declaration: { owner: OWNER_DID, name: "Proposal" },
			createdAt: "2026-10-01T00:00:00Z"
		},
		knot: "knot.test",
		git: { defaultBranch: "trunk", isEmpty: false }
	},
	counts: { stars: 1, issues: 2, pulls: 3, forks: 4 },
	public: true,
	complete: true
};

const makeEvent = (
	fetch: Fetch,
	{
		handle = OWNER_HANDLE,
		viewer,
		suffix = "",
		isDataRequest = false
	}: {
		handle?: string;
		viewer?: string;
		suffix?: string;
		isDataRequest?: boolean;
	} = {}
): Parameters<typeof load>[0] => {
	const url = new URL(`https://web.test/${handle}/proposal${suffix}`);
	return {
		url,
		params: { handle, repo: "proposal" },
		isDataRequest,
		depends: () => {},
		request: new Request(url),
		fetch,
		parent: async () => ({
			publicConfig: { bobbinUrl: "https://bobbin.test", fosterKnotUrl: FOSTER_HOST },
			auth: viewer ? { did: viewer } : null
		})
	} as Parameters<typeof load>[0];
};

const caller = (body: unknown = fixture) => vi.fn<Fetch>(async () => Response.json(body));

const result = async (...args: Parameters<typeof makeEvent>) => {
	const data = await load(makeEvent(...args));
	expect(data).toBeDefined();
	return data!;
};

beforeEach(() => lookups.configure(60_000));
afterEach(() => {
	lookups.configure(0);
	vi.useRealTimers();
});

describe("repository layout", () => {
	it("loads public chrome in one anonymous read", async () => {
		const fetch = caller();
		const event = makeEvent(fetch);
		const depends = vi.spyOn(event, "depends");
		const data = await load(event);

		expect(depends).toHaveBeenCalledWith(REPO_OVERVIEW);
		expect(data).toMatchObject({
			repo: {
				name: "Proposal",
				rkey: "proposal",
				ownerHandle: OWNER_HANDLE,
				repoDid: REPO_DID,
				knot: "knot.test",
				displayDescription: null,
				git: fixture.repo.git
			},
			counts: fixture.counts,
			viewerStarRkey: null,
			viewerSubscriptionRkey: null,
			viewerAccess: { role: "none", canPush: false },
			source: null,
			knotInfo: { needsUpgrade: null }
		});
		expect(fetch).toHaveBeenCalledTimes(1);
		const [input, init] = fetch.mock.calls[0];
		const url = new URL(String(input));
		expect(url.pathname).toBe(`/xrpc/${NSID}`);
		expect(Object.fromEntries(url.searchParams)).toEqual({
			owner: OWNER_HANDLE,
			name: "proposal",
			canonicalOnly: "true"
		});
		expect(init?.credentials).toBe("omit");
	});

	it("renders the description once for the header and the page meta", async () => {
		const description = "a **bold** idea with `code` and <b>tags</b>";
		const withDescription = { ...fixture.repo, value: { ...fixture.repo.value, description } };
		const data = await result(caller({ ...fixture, repo: withDescription }));

		expect(data.repo).toMatchObject({
			description,
			displayDescription: {
				html: "a <strong>bold</strong> idea with <code>code</code> and &lt;b&gt;tags&lt;/b&gt;",
				text: "a bold idea with code and tags"
			}
		});
	});

	it("does not share signed-in viewer state", async () => {
		const fetch = caller({
			...fixture,
			viewer: {
				starRkey: "star",
				subscriptionRkey: "subscription",
				role: "collaborator"
			}
		});
		const data = await result(fetch, { viewer: VIEWER_DID });
		await result(fetch, { viewer: VIEWER_DID });

		expect(fetch).toHaveBeenCalledTimes(2);
		expect(new URL(String(fetch.mock.calls[0][0])).searchParams.get("viewer")).toBe(VIEWER_DID);
		expect(data).toMatchObject({
			viewerStarRkey: "star",
			viewerSubscriptionRkey: "subscription",
			viewerAccess: { role: "collaborator", canPush: true, canAdminister: false }
		});
		const anonymous = caller();
		expect((await result(anonymous)).viewerStarRkey).toBeNull();
		expect(anonymous).toHaveBeenCalledTimes(1);
	});

	it("does not use the anonymous cache for an invalid viewer cookie", async () => {
		const fetch = caller();
		await result(fetch);
		await result(fetch, { viewer: "not-a-did" });
		expect(fetch).toHaveBeenCalledTimes(2);
		expect(new URL(String(fetch.mock.calls[1][0])).searchParams.has("viewer")).toBe(false);
	});

	it("renders fork attribution and the foster-knot upgrade hint", async () => {
		const source = { ownerHandle: "upstream.test", name: "upstream" };
		const fetch = caller({ ...fixture, source, repoPds: `https://${FOSTER_HOST}` });
		expect(await result(fetch)).toMatchObject({
			source,
			repo: { pds: `https://${FOSTER_HOST}` },
			knotInfo: { needsUpgrade: "foster-knot" }
		});
		expect(fetch).toHaveBeenCalledTimes(1);
	});

	it("keeps a private repository hidden even if the viewer cookie names its owner", async () => {
		const fetch = vi.fn<Fetch>(async () =>
			Response.json({ error: "NotFound" }, { status: 404 })
		);
		await expect(load(makeEvent(fetch, { viewer: OWNER_DID }))).rejects.toMatchObject({
			status: 404
		});
		await expect(load(makeEvent(fetch))).rejects.toMatchObject({ status: 404 });
		expect(fetch).toHaveBeenCalledTimes(2);
		expect(new URL(String(fetch.mock.calls[0][0])).searchParams.get("viewer")).toBe(OWNER_DID);
	});

	it("loads private chrome and syncing status without sharing it", async () => {
		const uri = fixture.repo.uri;
		const fetch = vi.fn<Fetch>(async (input) => {
			const url = new URL(String(input));
			if (url.pathname.endsWith("/org.tangled.query.enrichResponse")) {
				return Response.json({
					output: { items: [{ uri }] },
					data: {
						[uri]: {
							"org.tangled.repo.manifest:.": {
								"org.tangled.repo.defs#repoViewBasic": {
									private: true,
									syncing: true
								}
							}
						}
					}
				});
			}
			if (url.searchParams.get("viewer") !== OWNER_DID) {
				return Response.json({ error: "RecordNotFound" }, { status: 404 });
			}
			return Response.json({ ...fixture, public: false, viewer: { role: "owner" } });
		});
		const data = await result(fetch, { viewer: OWNER_DID });
		expect(data.repo).toMatchObject({ private: true });
		expect(data.viewerAccess).toMatchObject({ canAdminister: true });
		expect(await data.syncing).toBe(true);
		await expect(load(makeEvent(fetch))).rejects.toMatchObject({ status: 404 });
		expect(fetch).toHaveBeenCalledTimes(3);
	});

	it("shows its owner a repo the knot already published as public", async () => {
		const published = { ...fixture.repo.value, visibility: "public" };
		const fetch = vi.fn<Fetch>(async (input) => {
			if (new URL(String(input)).searchParams.get("viewer") !== OWNER_DID) {
				return Response.json({ error: "RecordNotFound" }, { status: 404 });
			}
			return Response.json({
				...fixture,
				repo: { ...fixture.repo, value: published },
				public: false,
				viewer: { role: "owner" }
			});
		});
		expect((await result(fetch, { viewer: OWNER_DID })).repo).toMatchObject({ private: false });
		await expect(load(makeEvent(fetch))).rejects.toMatchObject({ status: 404 });
	});

	it("does not retain an unexpectedly private response", async () => {
		const fetch = caller({
			...fixture,
			public: false,
			owner: { did: OWNER_DID, handle: "alias.test" }
		});
		await expect(load(makeEvent(fetch))).rejects.toMatchObject({ status: 404 });
		fetch.mockImplementation(async () => Response.json(fixture));
		expect((await result(fetch)).counts).toEqual(fixture.counts);
		expect(fetch).toHaveBeenCalledTimes(2);
	});

	it("coalesces anonymous reads and expires the response after five seconds", async () => {
		vi.useFakeTimers();
		const fetch = caller();
		const [first, second] = await Promise.all([result(fetch), result(fetch)]);
		expect(first.counts).toEqual(second.counts);
		expect(fetch).toHaveBeenCalledTimes(1);
		vi.advanceTimersByTime(4_999);
		await result(fetch);
		expect(fetch).toHaveBeenCalledTimes(1);
		vi.advanceTimersByTime(1);
		await result(fetch);
		expect(fetch).toHaveBeenCalledTimes(2);
	});

	it("does not retain an incomplete response or a failed request", async () => {
		const fetch = caller({ ...fixture, complete: false });
		fetch.mockResolvedValueOnce(Response.json({ error: "UpstreamFailed" }, { status: 502 }));
		await expect(load(makeEvent(fetch))).rejects.toMatchObject({ status: 502 });
		expect((await result(fetch)).counts).toEqual(fixture.counts);
		fetch.mockImplementation(async () => Response.json(fixture));
		expect((await result(fetch)).counts).toEqual(fixture.counts);
		expect(fetch).toHaveBeenCalledTimes(3);
	});

	it("addresses the repo by did when the handle is invalid", async () => {
		const did = "did:web:opensocial.group%3A444";
		const fetch = caller({ ...fixture, owner: { did, handle: "handle.invalid" } });
		expect(await (await result(fetch, { handle: did })).repo).toMatchObject({
			ownerHandle: did
		});
		expect(new URL(String(fetch.mock.calls[0][0])).searchParams.get("owner")).toBe(did);
	});

	it.each([false, true])(
		"redirects a did to a valid handle, including data requests=%s",
		async (isDataRequest) => {
			const fetch = caller({ redirect: OWNER_HANDLE });
			await expect(
				load(
					makeEvent(fetch, {
						handle: OWNER_DID,
						suffix: "/tree/trunk/a%20b?x=y",
						isDataRequest
					})
				)
			).rejects.toMatchObject({
				status: 307,
				location: `/${OWNER_HANDLE}/proposal/tree/trunk/a%20b?x=y`
			});
			expect(fetch).toHaveBeenCalledTimes(1);
		}
	);

	it("leaves a handle alias on data navigation to the existing client redirect", async () => {
		const fetch = caller();
		const data = await result(fetch, { handle: "previous.test", isDataRequest: true });
		expect(await data.repo).toMatchObject({ ownerHandle: OWNER_HANDLE });
		expect(new URL(String(fetch.mock.calls[0][0])).searchParams.get("canonicalOnly")).toBe(
			"false"
		);
	});
});
