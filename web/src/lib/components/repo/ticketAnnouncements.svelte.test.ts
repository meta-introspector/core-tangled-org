import fc from "fast-check";
import { flushSync, mount, unmount } from "svelte";
import { expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
import type { GitRepoInfo } from "#lib/components/repo/types.ts";
import type { ComposeData } from "#lib/api/pullCompose.ts";
import { regressions } from "#lib/testing/pbt.ts";
import IssueForm from "#lib/components/repo/issues/IssueForm.svelte";
import PullCompose from "#lib/components/repo/pulls/PullCompose.svelte";

const { createTicket, openPull, goto } = vi.hoisted(() => ({
	createTicket: vi.fn(),
	openPull: vi.fn(),
	goto: vi.fn()
}));
vi.mock("$app/state", () => ({ page: { data: {} } }));
vi.mock("$app/navigation", () => ({ goto, afterNavigate: () => {} }));
vi.mock("#lib/components/ui/MarkdownEditor.svelte", () => ({
	default: () => ({ resolveMentions: async () => mentions })
}));
vi.mock("#lib/components/repo/DiffView.svelte", () => ({ default: () => ({}) }));
vi.mock("#lib/api/ticket.ts", async (original) => ({
	...(await original<typeof import("#lib/api/ticket.ts")>()),
	createTicket
}));
vi.mock("#lib/api/pull.ts", async (original) => ({
	...(await original<typeof import("#lib/api/pull.ts")>()),
	openPull
}));
vi.mock("#lib/api/awaitRecord.ts", async (original) => ({
	...(await original<typeof import("#lib/api/awaitRecord.ts")>()),
	awaitIndexedOrSaved: async () => {}
}));

const cid = "bafkreifqrrwn3ioqkrquhibb3csu6i3kogd76uk6ktptc7s5exim6rfu6u";
const did = "did:plc:repoproof";
const actor = "did:plc:alice";
const bobbinUrl = "https://bobbin.test";
const mentions = [
	{ $type: "org.tangled.markup.markdown#mentionUser", handle: "ada.test", did: "did:plc:ada" }
];
const markup = { repo: "alice.test/core", ref: "main", host: "tangled.test" };
const compose: ComposeData = {
	commits: [],
	commitsError: "",
	mergeBase: "a".repeat(40),
	sourceHead: "b".repeat(40),
	sourceRepoPath: "alice.test/core",
	branches: [],
	sourceBranches: [],
	forkBranches: [],
	forks: [],
	source: "branch",
	sourceBranch: "feature",
	targetBranch: "main",
	fork: "",
	patch: "",
	sourceRepoDid: did,
	sourceKnot: "knot.test",
	showDetails: true,
	prefillError: ""
};

const submit = async (kind: "issues" | "pulls", isPrivate: boolean, rkey: string) => {
	const base = `/alice.test/core/${kind}`;
	const restorePath = location.href;
	const uri = `at://${did}/org.tangled.track.ticket/${rkey}`;
	const saved = { uri, cid };
	const write = (kind === "issues" ? createTicket : openPull)
		.mockReset()
		.mockResolvedValue(saved);
	goto.mockClear();
	const pds = vi.fn(async (_path: string, _init?: RequestInit) =>
		Response.json({ uri: `at://${actor}/org.tangled.feed.subscription/subscribed`, cid })
	);
	const fetch = vi.fn(async (_input: RequestInfo | URL, _init?: RequestInit) =>
		Response.json({})
	);
	const agent = { sub: actor, handle: pds } as unknown as OAuthUserAgent;
	const auth = {
		currentDid: actor,
		accounts: [{ did: actor, handle: "alice.test" }],
		bobbinUrl,
		agentFor: async () => agent
	} as unknown as Auth;
	const repo: GitRepoInfo = {
		uri: `at://${actor}/org.tangled.repo/owned`,
		rkey: "owned",
		ownerDid: actor,
		ownerHandle: "alice.test",
		name: "core",
		repoDid: did,
		knot: "knot.test",
		private: isPrivate,
		git: { defaultBranch: "main", isEmpty: false }
	};
	const target = document.body.appendChild(document.createElement("div"));
	const options = { target, context: new Map([[AUTH_KEY, auth]]) };
	const onsaved = vi.fn();
	let component: ReturnType<typeof mount> | undefined;
	try {
		history.replaceState(history.state, "", `${base}/new/`);
		vi.stubGlobal("fetch", fetch);
		component =
			kind === "issues"
				? mount(IssueForm, {
						...options,
						props: { repo, repoDid: did, markup, onsaved, oncancel: () => {} }
					})
				: mount(PullCompose, {
						...options,
						props: {
							repo,
							ownerHandle: repo.ownerHandle,
							repoDid: did,
							repoName: repo.name,
							bobbinUrl,
							markup,
							compose
						}
					});
		flushSync();
		const title = target.querySelector<HTMLInputElement>('input[name="title"]')!;
		title.value = `change ${rkey}`;
		title.dispatchEvent(new Event("input", { bubbles: true }));
		flushSync();
		const button = target.querySelector<HTMLButtonElement>('button[type="submit"]')!;
		expect(button.disabled).toBe(false);
		button.click();
		await vi.waitFor(
			() =>
				expect(
					kind === "issues" ? onsaved : goto,
					target.textContent ?? ""
				).toHaveBeenCalledOnce(),
			{
				interval: 1
			}
		);
		expect(write).toHaveBeenCalledOnce();
		expect(write.mock.lastCall?.[1]).toEqual({ knot: repo.knot, private: isPrivate });
		expect(write.mock.lastCall?.[3]).toMatchObject({ mentions });
		if (isPrivate) {
			expect(pds, "private subscription write").not.toHaveBeenCalled();
			expect(fetch, "private IndexNow request").not.toHaveBeenCalled();
		} else {
			expect(pds, "public subscription write").toHaveBeenCalledOnce();
			const [path, init] = pds.mock.calls[0];
			expect(path).toBe("/xrpc/com.atproto.repo.createRecord");
			expect(JSON.parse(String(init?.body))).toMatchObject({
				collection: "org.tangled.feed.subscription",
				record: { subject: { uri } }
			});
			expect(fetch, "public IndexNow request").toHaveBeenCalledOnce();
			const [endpoint, request] = fetch.mock.calls[0];
			expect(endpoint).toBe("/_internal/indexnow");
			expect(JSON.parse(String(request?.body))).toEqual({
				urls: [`https://tangled.org${base}/${rkey}`]
			});
		}
	} finally {
		if (component) await unmount(component);
		target.remove();
		history.replaceState(history.state, "", restorePath);
		vi.unstubAllGlobals();
	}
};

it("writes public announcements only after creating a public issue or pull", async () => {
	await regressions("unused", { numRuns: 25, persist: false, verbose: false }).run(
		fc.asyncProperty(fc.nat(), async (id) => {
			for (const kind of ["issues", "pulls"] as const) {
				await submit(kind, true, `ticket${id}`);
				await submit(kind, false, `ticket${id}`);
			}
		})
	);
}, 30_000);
