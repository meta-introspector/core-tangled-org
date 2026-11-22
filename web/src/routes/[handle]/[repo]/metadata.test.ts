import { createRawSnippet } from "svelte";
import { render } from "svelte/server";
import { describe, expect, it, vi } from "vitest";
import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
import type { RepoInfo } from "#lib/components/repo/types.ts";
import Layout from "./+layout@.svelte";
import Issue from "#routes/[handle]/[repo]/issues/[rkey]/+page.svelte";

const { page } = vi.hoisted(() => ({
	page: {
		params: { handle: "alice.test", repo: "secret", rkey: "1" },
		route: { id: "" },
		url: new URL("https://tangled.test/alice.test/secret"),
		data: {
			meta: {} as { noindex?: boolean; title?: string; description?: string; image?: string }
		}
	}
}));
vi.mock("$app/state", () => ({ page }));
vi.mock("#lib/components/repo/RepoChrome.svelte", () => ({ default: () => {} }));
vi.mock("#lib/components/repo/issues/IssueThreadView.svelte", () => ({ default: () => {} }));

const head = async (route: string, isPrivate: boolean, noindex = false) => {
	page.route.id = `/[handle]/[repo]${route}`;
	page.data.meta = {
		noindex,
		title: "secret child title",
		description: "secret child summary",
		image: "https://ogre.test/secret-child-card"
	};
	const repo = {
		ownerHandle: "alice.test",
		name: "secret",
		description: "secret notes",
		private: isPrivate
	} satisfies Partial<RepoInfo>;
	const context = new Map([[AUTH_KEY, { agent: null } as unknown as Auth]]);
	let issueHead = "";
	if (route === "/issues/[rkey]") {
		const result = await render(Issue, {
			props: {
				data: {
					repo,
					page: {
						kind: "ok",
						issue: { title: "secret issue title", rkey: "1", createdAt: "2026-11-22" },
						summary: "secret issue summary",
						comments: { total: 0 }
					},
					viewerAccess: { canPush: false }
				} as never
			},
			context
		});
		issueHead = result.head;
	}
	const { head } = await render(Layout, {
		props: {
			data: { repo, counts: null },
			children: createRawSnippet(() => ({ render: () => "<div></div>" }))
		},
		context
	});
	return head + issueHead;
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

describe("repository social cards", () => {
	it.each(["", "/tree/[ref]/[...path]", "/issues/[rkey]"])(
		"only shares generic metadata for a private repo on %s",
		async (route) => {
			const rendered = await head(route, true);
			for (const [tag, content] of [
				["title", "Private repository · Tangled"],
				["description", "This repository is private."],
				["image", "https://assets.tangled.network/og-image.jpg"]
			]) {
				for (const [attr, prefix] of [
					["property", "og"],
					["name", "twitter"]
				]) {
					const values = [
						...rendered.matchAll(
							new RegExp(`${attr}="${prefix}:${tag}" content="([^"]*)"`, "g")
						)
					];
					expect(values.map((match) => match[1])).toEqual([content]);
				}
			}
			expect(rendered).not.toContain('property="og:url"');
		}
	);

	it("keeps page-specific metadata for a public repo", async () => {
		expect(await head("/tree/[ref]/[...path]", false)).toContain(
			'content="secret child title · Tangled"'
		);
		expect(await head("/issues/[rkey]", false)).toContain(
			'content="secret issue title · secret · Tangled"'
		);
	});
});
