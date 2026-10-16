import { describe, expect, it, vi } from "vitest";
import { load as handleLayoutLoad } from "#routes/[handle]/+layout.ts";
import { load as repoLayoutLoad } from "#routes/[handle]/[repo]/+layout.server.ts";
import { REPO_OWNER_DOCS } from "#lib/api/descriptors.ts";
import { ACCOUNT_MODERATION, PROFILE_MODERATION } from "#lib/api/moderationLabels.ts";
import { TYPE_MINIDOC, type LabelsDescriptor, type Sidecar } from "#lib/api/enrich.ts";

const labeled = (ref: string, of: LabelsDescriptor, val: string): Sidecar => ({
	[ref]: {
		[of.source]: {
			[of.type]: {
				labels: [{ src: "did:plc:labeler", uri: ref, val, cts: "2026-10-01T00:00:00.000Z" }]
			}
		}
	}
});

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
const OWNER_DID = "did:plc:wshs7t2adsemcrrd4snkeqli";

const jsonResponse = (body: unknown, status = 200): Response =>
	new Response(JSON.stringify(body), {
		status,
		headers: { "content-type": "application/json" }
	});

const makeMockFetch = () =>
	vi.fn<typeof fetch>().mockImplementation(async (input, init) => {
		const str = String(input);
		const bodyStr = init?.body ? String(init.body) : "";

		// resolveMiniDoc fails for repo DID
		if (
			str.includes("resolveMiniDoc") ||
			(bodyStr.includes("resolveMiniDoc") && !bodyStr.includes(REPO_OWNER_DOCS.source))
		) {
			return jsonResponse({ error: "InvalidRequest", message: "Failed to get DID doc" }, 400);
		}

		// getRepoByRepoDid enrich response
		if (bodyStr.includes("getRepoByRepoDid")) {
			return jsonResponse({
				output: {
					uri: `at://${REPO_DID}/org.tangled.repo.manifest/self`,
					value: {
						$type: "org.tangled.repo.manifest",
						declaration: { owner: OWNER_DID, name: "core" }
					}
				},
				data: {
					[OWNER_DID]: {
						[REPO_OWNER_DOCS.source]: {
							[TYPE_MINIDOC]: { did: OWNER_DID, handle: "tangled.org" }
						}
					}
				}
			});
		}

		return jsonResponse({}, 404);
	});

describe("/[handle] canonical navigation", () => {
	it.each(["", "/some-repo", "/some-repo/issues"])(
		"preserves the %s suffix and search parameters",
		async (suffix) => {
			const event = {
				url: new URL(`http://web.test/${OWNER_DID}${suffix}?test=value`),
				params: { handle: OWNER_DID },
				fetch: vi.fn<typeof fetch>().mockImplementation(async (_input, init) => {
					if (String(init?.body).includes("resolveMiniDoc")) {
						return jsonResponse({
							output: { did: OWNER_DID, handle: "tangled.org" },
							data: {}
						});
					}
					return jsonResponse({}, 404);
				}),
				parent: async () => ({
					publicConfig: { bobbinUrl: "https://bobbin.test" },
					auth: null
				}),
				route: { id: `/[handle]${suffix}` }
			} as never;

			await expect(handleLayoutLoad(event)).rejects.toMatchObject({
				status: 307,
				location: `/tangled.org${suffix}?test=value`
			});
		}
	);
});

describe("/[handle] repoDID navigation", () => {
	it("redirects /[repoDID] to /[ownerHandle]/[repoName]", async () => {
		const fetchMock = makeMockFetch();
		const event = {
			url: new URL(`http://web.test/${REPO_DID}`),
			params: { handle: REPO_DID },
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				auth: null
			}),
			route: { id: "/[handle]" }
		} as never;

		await expect(handleLayoutLoad(event)).rejects.toMatchObject({
			status: 307,
			location: "/tangled.org/core"
		});
	});

	it("preserves search params when redirecting /[repoDID]", async () => {
		const fetchMock = makeMockFetch();
		const event = {
			url: new URL(`http://web.test/${REPO_DID}?tab=stars`),
			params: { handle: REPO_DID },
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				auth: null
			}),
			route: { id: "/[handle]" }
		} as never;

		await expect(handleLayoutLoad(event)).rejects.toMatchObject({
			status: 307,
			location: "/tangled.org/core?tab=stars"
		});
	});

	it("redirects /[repoDID]/[subpath] to /[ownerHandle]/[repoName]/[subpath]", async () => {
		const fetchMock = makeMockFetch();
		const event = {
			url: new URL(`http://web.test/${REPO_DID}/issues`),
			params: { handle: REPO_DID, repo: "issues" },
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				auth: null
			}),
			route: { id: "/[handle]/[repo]/issues" }
		} as never;

		await expect(repoLayoutLoad(event)).rejects.toMatchObject({
			status: 307,
			location: "/tangled.org/core/issues"
		});
	});
});

describe("/[handle] moderation", () => {
	const PROFILE_URI = `at://${OWNER_DID}/org.tangled.actor.profile/self`;

	const load = (labels: { account?: string; profile?: string; noProfile?: boolean }) =>
		handleLayoutLoad({
			url: new URL("http://web.test/tangled.org"),
			params: { handle: "tangled.org" },
			fetch: vi.fn<typeof fetch>().mockImplementation(async (_input, init) => {
				const body = String(init?.body);
				if (body.includes("resolveMiniDoc")) {
					return jsonResponse({
						output: { did: OWNER_DID, handle: "tangled.org" },
						data: labels.account
							? labeled(OWNER_DID, ACCOUNT_MODERATION, labels.account)
							: {}
					});
				}
				if (body.includes("getProfile") && !labels.noProfile) {
					return jsonResponse({
						output: { uri: PROFILE_URI, value: { $type: "org.tangled.actor.profile" } },
						data: labels.profile
							? labeled(PROFILE_URI, PROFILE_MODERATION, labels.profile)
							: {}
					});
				}
				return jsonResponse({}, 404);
			}),
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				auth: null
			}),
			route: { id: "/[handle]" }
		} as never) as Promise<{ moderation: Promise<unknown> }>;

	it("reads account labels without a profile record", async () => {
		const data = await load({ account: "!warn", noProfile: true });
		await expect(data.moderation).resolves.toEqual({ level: "warn", target: OWNER_DID });
	});

	it("reads labels on the profile record alone", async () => {
		const data = await load({ profile: "!hide" });
		await expect(data.moderation).resolves.toEqual({ level: "hide", target: PROFILE_URI });
	});

	it("lets the stronger decision win", async () => {
		const data = await load({ account: "!warn", profile: "!hide" });
		await expect(data.moderation).resolves.toEqual({ level: "hide", target: PROFILE_URI });
	});

	it("prefers the account's decision on a tie", async () => {
		const data = await load({ account: "!warn", profile: "!warn" });
		await expect(data.moderation).resolves.toEqual({ level: "warn", target: OWNER_DID });
	});

	it("leaves unlabeled profiles alone", async () => {
		const data = await load({});
		await expect(data.moderation).resolves.toBeUndefined();
	});
});
