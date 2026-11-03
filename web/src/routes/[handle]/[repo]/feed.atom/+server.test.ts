import { beforeEach, describe, expect, it, vi } from "vitest";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { TYPE_MINIDOC } from "#lib/api/enrich.ts";
import { GET } from "#routes/[handle]/[repo]/feed.atom/+server.ts";

const OWNER_DID = "did:plc:kelp";
const AUTHOR_DID = "did:plc:weevil";

const resolvedRepo = vi.hoisted(() => ({ resolveRepoFromParams: vi.fn() }));
vi.mock("#lib/server/repo.ts", () => resolvedRepo);
const search = vi.hoisted(() => ({ searchTickets: vi.fn() }));
vi.mock("#lib/api/ticketSearch.ts", () => search);

const hit = {
	uri: `at://${AUTHOR_DID}/org.tangled.track.ticket/3kissue`,
	value: {
		title: { text: "the kelp harvest wasn't good this season, it rots in storage" },
		createdAt: "2026-11-01T00:00:00.000Z"
	},
	state: "open",
	commentCount: 0
};

const feedBody = async (doc: { did: string; handle: string }, authorHandle: string) => {
	resolvedRepo.resolveRepoFromParams.mockResolvedValue({
		ctx: {},
		git: { ctx: {}, repo: "did:plc:reef" },
		doc,
		view: {}
	});
	search.searchTickets.mockResolvedValue({
		output: { hits: [hit] },
		data: {
			[AUTHOR_DID]: {
				[TICKET_AUTHOR_DOCS.source]: {
					[TYPE_MINIDOC]: { did: AUTHOR_DID, handle: authorHandle }
				}
			}
		}
	});

	const url = new URL(`http://web.test/${doc.did}/reef/feed.atom?include=issues`);
	const event = {
		url,
		params: { handle: doc.did, repo: "reef" },
		request: new Request(url),
		fetch: vi.fn()
	} as unknown as Parameters<typeof GET>[0];

	const response = await GET(event);
	return await response.text();
};

beforeEach(() => {
	resolvedRepo.resolveRepoFromParams.mockReset();
	search.searchTickets.mockReset();
});

describe("GET /[handle]/[repo]/feed.atom", () => {
	it("shows repo/ticket authors by DID when handles are invalid", async () => {
		const body = await feedBody({ did: OWNER_DID, handle: "handle.invalid" }, "handle.invalid");

		expect(body).toContain(`http://web.test/${OWNER_DID}/reef/issues/3kissue`);
		expect(body).toContain(`@${AUTHOR_DID} opened issue`);
		expect(body).not.toContain("handle.invalid");
	});

	it("valid handle in all links", async () => {
		const body = await feedBody({ did: OWNER_DID, handle: "nel.pet" }, "kelp.test");

		expect(body).toContain("http://web.test/nel.pet/reef/issues/3kissue");
		expect(body).toContain("@kelp.test opened issue");
		expect(body).not.toContain(OWNER_DID);
	});
});
