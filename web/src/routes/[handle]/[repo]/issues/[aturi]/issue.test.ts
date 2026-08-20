import { describe, expect, it, vi } from "vitest";
import { load } from "./+page";
import { ISSUE_AUTHOR_DOCS } from "$lib/api/descriptors";
import { TYPE_MINIDOC } from "$lib/api/enrich";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
const AUTHOR_DID = "did:plc:2zcfjzyocp6kapg6jc4eacok";
const ISSUE_URI = `at://${AUTHOR_DID}/sh.tangled.repo.issue/3mgftgdw6ad22`;

const jsonResponse = (body: unknown, status = 200): Response =>
	new Response(JSON.stringify(body), {
		status,
		headers: { "content-type": "application/json" }
	});

const issueResponse = () =>
	jsonResponse({
		output: {
			uri: ISSUE_URI,
			cid: "bafyreidakrovoxr2yfueukylm44kthte5g3usyex27e5cqv3nkze7tfxb4",
			value: {
				title: "bug: login fails",
				body: "steps to reproduce",
				createdAt: "2026-08-04T09:00:00.000Z"
			}
		},
		data: {
			[AUTHOR_DID]: {
				[ISSUE_AUTHOR_DOCS.source]: {
					[TYPE_MINIDOC]: { did: AUTHOR_DID, handle: "andrew.heiss.phd" }
				}
			}
		}
	});

const makeEvent = (fetchOverride?: typeof fetch) => {
	const fetchMock =
		fetchOverride ??
		vi.fn<typeof fetch>().mockImplementation(async (input, init) => {
			const str = String(input);
			const bodyStr = init?.body ? String(init.body) : "";
			if (bodyStr.includes("getIssue") || str.includes("getIssue")) return issueResponse();
			if (str.includes("listIssueStates")) return jsonResponse({ items: [] });
			if (bodyStr.includes("listComments") || str.includes("listComments"))
				return jsonResponse({ output: { items: [] }, data: {} });
			if (bodyStr.includes("listReactions") || str.includes("listReactions"))
				return jsonResponse({ output: { items: [] }, data: {} });
			return jsonResponse({ output: { items: [] }, data: {} });
		});

	return {
		fetchMock,
		event: {
			url: new URL("http://web.test/alice.test/core/issues/" + encodeURIComponent(ISSUE_URI)),
			params: {
				handle: "alice.test",
				repo: "core",
				aturi: ISSUE_URI
			},
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: {
					repoDid: REPO_DID,
					ownerHandle: "alice.test",
					name: "core",
					defaultBranch: Promise.resolve("main")
				},
				counts: Promise.resolve({ stars: 0, issues: 1, pulls: 0, forks: 0 }),
				auth: { did: AUTHOR_DID }
			})
		} as never
	};
};

describe("issue detail load", () => {
	it("returns streamed page promise that resolves to ok kind", async () => {
		const { event } = makeEvent();
		const data = (await load(event))!;

		expect(data.page).toBeInstanceOf(Promise);
		const result = await data.page;
		if (result.kind === "error") {
			throw new Error(`got error: ${result.message}`);
		}
		expect(result.kind).toBe("ok");
		if (result.kind === "ok") {
			expect(result.issue).toMatchObject({
				uri: ISSUE_URI,
				title: "bug: login fails",
				authorDid: AUTHOR_DID,
				authorHandle: "andrew.heiss.phd",
				state: "open"
			});
			expect(result.comments).toEqual([]);
		}
	});

	it("returns 404 when the issue is missing", async () => {
		const fetchMock = vi.fn<typeof fetch>().mockImplementation(async () => {
			return jsonResponse({ error: "RecordNotFound", message: "no such issue" }, 404);
		});
		const { event } = makeEvent(fetchMock);

		await expect(load(event)).rejects.toMatchObject({ status: 404 });
	});

	it("returns 500 when the issue load fails", async () => {
		const fetchMock = vi.fn<typeof fetch>().mockImplementation(async () => {
			return jsonResponse({ error: "InternalError", message: "db down" }, 500);
		});
		const { event } = makeEvent(fetchMock);

		await expect(load(event)).rejects.toMatchObject({
			status: 500,
			body: { message: "db down" }
		});
	});
});
