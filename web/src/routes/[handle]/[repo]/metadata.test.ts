import { createRawSnippet } from "svelte";
import { render } from "svelte/server";
import { describe, expect, it, vi } from "vitest";
import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
import type { RepoInfo } from "#lib/components/repo/types.ts";
import Layout from "./+layout@.svelte";

const { page } = vi.hoisted(() => ({
	page: {
		params: { handle: "alice.test", repo: "secret" },
		route: { id: "" },
		url: new URL("https://tangled.test/alice.test/secret"),
		data: { meta: {} }
	}
}));
vi.mock("$app/state", () => ({ page }));
vi.mock("#lib/components/repo/RepoChrome.svelte", () => ({ default: () => {} }));

const head = async (route: string, isPrivate: boolean, noindex = false) => {
	page.route.id = `/[handle]/[repo]${route}`;
	page.data.meta = { noindex };
	const repo = {
		ownerHandle: "alice.test",
		name: "secret",
		description: "secret notes",
		private: isPrivate
	} satisfies Partial<RepoInfo>;
	const { head } = await render(Layout, {
		props: {
			data: { repo, counts: null },
			children: createRawSnippet(() => ({ render: () => "<div></div>" }))
		},
		context: new Map([[AUTH_KEY, { agent: null } as unknown as Auth]])
	});
	return head;
};

const robots = '<meta name="robots" content="noindex, nofollow"/>';

describe("repository metadata", () => {
	it.each(["", "/tree/[ref]/[...path]", "/issues/[rkey]"])(
		"keeps a private repository out of search results on %s even if page meta opts in",
		async (route) => {
			expect(await head(route, true)).toContain(robots);
		}
	);

	it("lets a public page opt out of indexing", async () => {
		expect(await head("", false)).not.toContain(robots);
		expect(await head("/search", false, true)).toContain(robots);
	});
});
