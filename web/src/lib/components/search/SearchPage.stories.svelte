<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { Did } from "@atcute/lexicons/syntax";
	import MockFetch from "#storybook/MockFetch.svelte";
	import { mockAccounts } from "#storybook/MockAuth.svelte";
	import Topbar from "#lib/components/shell/Topbar.svelte";
	import CodeSearchTab from "#lib/components/search/tabs/CodeSearchTab.svelte";
	import RepoSearchTab from "#lib/components/search/tabs/RepoSearchTab.svelte";
	import type { RepoSearchOutcome } from "#lib/components/search/repoSearch.ts";
	import type { RepoCardData } from "#lib/components/profile/types.ts";
	import { searchResults } from "#fixtures/search.ts";

	type CodeResponse = "results" | "empty" | "error" | "pending";

	interface PageArgs {
		type: "repo" | "code";
		query: string;
		signedIn?: boolean;
		repos?: RepoSearchOutcome | Promise<RepoSearchOutcome> | null;
		code?: CodeResponse;
	}

	const user = { did: mockAccounts[0].did as Did, handle: mockAccounts[0].handle };

	const signedIn = {
		respond: (pathname: string) =>
			pathname.includes("getServiceAuth")
				? Response.json({ token: "fixture-jwt" })
				: Response.json({ error: "NotFound" }, { status: 404 })
	};

	const owners = ["alice.tngl.sh", "oppi.li", "anirudh.fi", "boltless.me", "eti.tf"];
	const descriptions = [
		"A fast, friendly static site generator with incremental rebuilds.",
		"Self-hostable git forge built on the AT Protocol.",
		"Tiny terminal UI toolkit with zero dependencies.",
		"Experiments in content-addressed build caching across machines and CI runners alike.",
		undefined,
		"Bindings and examples for the knot server API."
	];
	const names = [
		"tangled-core",
		"spindle",
		"knotserver",
		"bobbin",
		"weaver",
		"loom",
		"skein",
		"shuttle",
		"warp-and-weft",
		"distaff"
	];

	const repo = (i: number): RepoCardData => ({
		name: `${names[i % names.length]}${i >= names.length ? `-${Math.floor(i / names.length)}` : ""}`,
		repoDid: `did:plc:searchrepo${i}`,
		ownerHandle: owners[i % owners.length],
		description: descriptions[i % descriptions.length],
		createdAt: "2026-08-19T12:00:00Z",
		language: ["Go", "Rust", "TypeScript", "OCaml", "Haskell", undefined][i % 6],
		stars: (i * 37) % 400,
		forks: i % 7,
		issues: i % 4,
		pulls: i % 3
	});

	const repoPage = (count: number): RepoSearchOutcome => ({
		result: { items: Array.from({ length: count }, (_, i) => repo(i)), total: count }
	});

	const codeResponse = (url: URL, mode: CodeResponse | undefined) => {
		if (!url.pathname.endsWith("/org.tangled.temp.search.searchCode")) return undefined;
		switch (mode) {
			case "pending":
				return new Promise<Response>(() => {});
			case "error":
				return Response.json(
					{ error: "InternalServerError", message: "Search backend is unavailable." },
					{ status: 502 }
				);
			case "empty":
				return Response.json({ results: [] });
			default:
				return url.searchParams.has("cursor")
					? Response.json({ results: searchResults.slice(0, 16) })
					: Response.json({ results: searchResults.slice(16), cursor: "page-2" });
		}
	};

	const { Story } = defineMeta({
		title: "Search/Page",
		parameters: { layout: "fullscreen", auth: false }
	});
</script>

{#snippet template(args: PageArgs)}
	<MockFetch respond={(url: URL) => codeResponse(url, args.code)}>
		<div class="flex min-h-screen flex-col bg-background-canvas text-foreground-default">
			<header class="top-0 z-20 w-full bg-background-default">
				<Topbar
					variant="app"
					user={args.signedIn ? user : null}
					accounts={args.signedIn ? [{ ...user, addedAt: 0 }] : []}
				/>
			</header>
			<main class="grow pb-2xl">
				{#if args.type === "code"}
					<CodeSearchTab query={args.query} />
				{:else}
					<RepoSearchTab query={args.query} page={1} results={args.repos ?? null} />
				{/if}
			</main>
		</div>
	</MockFetch>
{/snippet}

<Story name="Repositories: start" args={{ type: "repo", query: "" }} {template} />

<Story
	name="Repositories: results"
	args={{ type: "repo", query: "language:Rust loom", repos: repoPage(24) }}
	{template}
/>

<Story
	name="Repositories: no matches"
	args={{ type: "repo", query: "zzz-nothing", repos: repoPage(0) }}
	{template}
/>

<Story
	name="Repositories: loading"
	args={{ type: "repo", query: "loom", repos: new Promise<RepoSearchOutcome>(() => {}) }}
	{template}
/>

<Story
	name="Repositories: error"
	args={{
		type: "repo",
		query: "loom",
		repos: { result: null, error: "Could not search repositories. Try again." }
	}}
	{template}
/>

<Story
	name="Code: signed out"
	args={{ type: "code", query: "meow" }}
	parameters={{ auth: false }}
	{template}
/>

<Story
	name="Code: start"
	args={{ type: "code", query: "", signedIn: true }}
	parameters={{ auth: signedIn }}
	{template}
/>

<Story
	name="Code: results"
	args={{ type: "code", query: "meow", signedIn: true, code: "results" }}
	parameters={{ auth: signedIn }}
	{template}
/>

<Story
	name="Code: no matches"
	args={{ type: "code", query: "zzz-nothing", signedIn: true, code: "empty" }}
	parameters={{ auth: signedIn }}
	{template}
/>

<Story
	name="Code: loading"
	args={{ type: "code", query: "meow", signedIn: true, code: "pending" }}
	parameters={{ auth: signedIn }}
	{template}
/>

<Story
	name="Code: error"
	args={{ type: "code", query: "meow", signedIn: true, code: "error" }}
	parameters={{ auth: signedIn }}
	{template}
/>
