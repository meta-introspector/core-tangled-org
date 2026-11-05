import { describe, expect, it, vi } from "vitest";
import { load } from "./+page.server";
import type { LabelsDescriptor, Sidecar } from "#lib/api/enrich.ts";
import { ACCOUNT_MODERATION, recordModeration } from "#lib/api/moderationLabels.ts";
import { TICKET_COLLECTION } from "#lib/api/ticket.ts";
import type { Fetch } from "#lib/fetch.ts";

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
const AUTHOR_DID = "did:plc:2zcfjzyocp6kapg6jc4eacok";
const ISSUE_RKEY = "3mgftgdw6ad22";
const ISSUE_URI = `at://${REPO_DID}/org.tangled.track.ticket/${ISSUE_RKEY}`;

const jsonResponse = (body: unknown, status = 200): Response =>
	new Response(JSON.stringify(body), {
		status,
		headers: { "content-type": "application/json" }
	});

const issueResponse = (data: Sidecar = {}) =>
	jsonResponse({
		output: issueView,
		data
	});

const issueView = {
	uri: ISSUE_URI,
	cid: "bafyreidakrovoxr2yfueukylm44kthte5g3usyex27e5cqv3nkze7tfxb4",
	repo: { did: REPO_DID },
	author: { did: AUTHOR_DID, handle: "bob.tngl.sh" },
	title: { text: "bug: login fails" },
	body: { text: "steps to reproduce" },
	state: "open",
	createdAt: "2026-08-04T09:00:00.000Z"
};

const makeEvent = (fetchOverride?: Fetch, ticketData: Sidecar = {}) => {
	const fetchMock =
		fetchOverride ??
		vi.fn<Fetch>().mockImplementation(async (input, init) => {
			const str = String(input);
			const bodyStr = init?.body ? String(init.body) : "";
			if (bodyStr.includes("getTicketView")) return issueResponse(ticketData);
			if (bodyStr.includes("listComments") || str.includes("listComments"))
				return jsonResponse({ output: { items: [] }, data: {} });
			if (bodyStr.includes("listReactions") || str.includes("listReactions"))
				return jsonResponse({ output: { items: [] }, data: {} });
			return jsonResponse({ output: { items: [] }, data: {} });
		});

	return {
		fetchMock,
		event: {
			url: new URL(`http://web.test/alice.test/core/issues/${ISSUE_RKEY}`),
			params: {
				handle: "alice.test",
				repo: "core",
				rkey: ISSUE_RKEY
			},
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: {
					repoDid: REPO_DID,
					ownerHandle: "alice.test",
					name: "core",
					git: { defaultBranch: "main", isEmpty: false }
				},
				counts: Promise.resolve({ stars: 0, issues: 1, pulls: 0, forks: 0 }),
				auth: { did: AUTHOR_DID }
			})
		} as never
	};
};

describe("issue detail load", () => {
	it("returns the resolved page with the ok kind", async () => {
		const { event } = makeEvent();
		const data = (await load(event))!;

		const result = data.page;
		if (result.kind === "error") {
			throw new Error(`got error: ${result.message}`);
		}
		expect(result.kind).toBe("ok");
		if (result.kind === "ok") {
			expect(result.issue).toMatchObject({
				uri: ISSUE_URI,
				title: "bug: login fails",
				authorDid: AUTHOR_DID,
				authorHandle: "bob.tngl.sh",
				state: "open"
			});
			expect(result.comments).toEqual([]);
		}
	});

	it("returns 404 when the issue is missing", async () => {
		const fetchMock = vi.fn<Fetch>().mockImplementation(async () => {
			return jsonResponse({ error: "RecordNotFound", message: "no such issue" }, 404);
		});
		const { event } = makeEvent(fetchMock);

		await expect(load(event)).rejects.toMatchObject({ status: 404 });
	});

	it("returns 500 when the issue load fails", async () => {
		const fetchMock = vi.fn<Fetch>().mockImplementation(async () => {
			return jsonResponse({ error: "InternalError", message: "db down" }, 500);
		});
		const { event } = makeEvent(fetchMock);

		await expect(load(event)).rejects.toMatchObject({
			status: 500,
			body: { message: "db down" }
		});
	});

	describe("moderation", () => {
		const issueOf = async (ticketData: Sidecar) => {
			const { event } = makeEvent(undefined, ticketData);
			const result = await (await load(event))!.page;
			if (result.kind !== "ok") throw new Error(`got ${result.kind}`);
			return result.issue;
		};
		const ticketLabels = recordModeration(TICKET_COLLECTION);

		it("marks an issue whose record is labeled", async () => {
			const issue = await issueOf(labeled(ISSUE_URI, ticketLabels, "!warn"));
			expect(issue.moderation).toEqual({ level: "warn", target: ISSUE_URI });
		});

		it("marks an issue whose author is labeled", async () => {
			const issue = await issueOf(labeled(AUTHOR_DID, ACCOUNT_MODERATION, "!hide"));
			expect(issue.moderation).toEqual({ level: "hide", target: AUTHOR_DID });
		});

		it("lets the stronger decision win", async () => {
			const issue = await issueOf({
				...labeled(ISSUE_URI, ticketLabels, "!hide"),
				...labeled(AUTHOR_DID, ACCOUNT_MODERATION, "!warn")
			});
			expect(issue.moderation).toEqual({ level: "hide", target: ISSUE_URI });
		});

		it("prefers the author's account on a tie", async () => {
			const issue = await issueOf({
				...labeled(ISSUE_URI, ticketLabels, "!warn"),
				...labeled(AUTHOR_DID, ACCOUNT_MODERATION, "!warn")
			});
			expect(issue.moderation).toEqual({ level: "warn", target: AUTHOR_DID });
		});

		it("leaves unlabeled issues alone", async () => {
			const issue = await issueOf({});
			expect(issue.moderation).toBeUndefined();
		});
	});
});
