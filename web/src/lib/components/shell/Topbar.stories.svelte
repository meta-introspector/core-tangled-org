<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import type { Did } from "@atcute/lexicons/syntax";
	import type { AuthAccount } from "#lib/auth.svelte.ts";
	import Topbar from "#lib/components/shell/Topbar.svelte";
	import { mockAccounts } from "#storybook/MockAuth.svelte";
	import { installFetch } from "#storybook/installFetch.ts";

	const accounts: AuthAccount[] = mockAccounts
		.slice(0, 2)
		.map((account, index) => ({ ...account, did: account.did as Did, addedAt: index + 1 }));
	const user = { did: accounts[0].did, handle: accounts[0].handle };

	const names = ["loom", "loom-cli", "loomweave", "heddle-loom", "loom-docs"];

	const searchResponse = (url: URL, init?: RequestInit) => {
		if (!url.pathname.endsWith("/org.tangled.query.enrichResponse")) return undefined;
		const { params } = JSON.parse(String(init?.body)) as { params: { q: string } };
		if (params.q.includes("unreachable"))
			return Response.json({ error: "InternalServerError" }, { status: 500 });
		const hits = params.q.includes("zzz") ? [] : names;
		return Response.json({
			output: {
				hits: hits.map((name) => ({
					uri: `at://did:plc:${name}/org.tangled.repo.manifest/self`
				})),
				total: hits.length && 24
			},
			data: Object.fromEntries(
				hits.map((name, i) => [
					`at://did:plc:${name}/org.tangled.repo.manifest/self`,
					{
						"org.tangled.repo.manifest:.": {
							"org.tangled.repo.defs#repoViewBasic": {
								did: `did:plc:${name}`,
								slug: name,
								owner: { did: accounts[i % 2].did, handle: accounts[i % 2].handle },
								description:
									i % 2 ? undefined : "Weaving tools for the AT Protocol.",
								createdAt: "2026-08-19T12:00:00Z",
								primaryLanguage: ["Go", "Rust", "TypeScript"][i % 3],
								starCount: (i * 37) % 120
							}
						}
					}
				])
			)
		});
	};

	const typeQuery =
		(query: string, keys: string[] = []) =>
		async ({ canvasElement }: { canvasElement: HTMLElement }) => {
			const canvas = within(canvasElement);
			await userEvent.type(canvas.getByRole("combobox", { name: "Search" }), query);
			await canvas.findByText(/Showing|No results/);
			for (const key of keys) await userEvent.keyboard(key);
		};

	const { Story } = defineMeta({
		title: "Shell/Topbar",
		component: Topbar,
		tags: ["autodocs"],
		args: { variant: "app", user },
		beforeEach: () => installFetch(searchResponse)
	});
</script>

<Story name="One account" args={{ accounts: [accounts[0]] }} />

<Story name="Signed out" args={{ variant: "marketing", user: null }} />

<Story name="Signed out app" args={{ user: null }} />

<Story
	name="Signed out about menu"
	args={{ user: null }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: "About" }));
		const menu = await canvas.findByRole("menu");
		await expect(within(menu).getByRole("menuitem", { name: /blog/i })).toBeInTheDocument();
		await expect(
			within(menu).getByRole("menuitem", { name: "Privacy Policy" })
		).toBeInTheDocument();
	}}
/>

<Story name="Resolving session" args={{ user: null, loading: true }} />

<Story
	name="Switching account"
	args={{ accounts, onSwitchAccount: fn() }}
	play={async ({ canvasElement, args }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() => expect(args.onSwitchAccount).toHaveBeenCalledWith("did:plc:bob", undefined));
	}}
/>

<Story
	name="Search results"
	args={{ accounts: [accounts[0]] }}
	parameters={{ auth: true }}
	play={async (context) => {
		await typeQuery("loom", ["{ArrowDown}", "{ArrowDown}"])(context);
		const canvas = within(context.canvasElement);
		const options = canvas.getAllByRole("option");
		await expect(options).toHaveLength(5);
		await expect(options[1]).toHaveAttribute("aria-selected", "true");
		await expect(canvas.getByRole("combobox", { name: "Search" })).toHaveAttribute(
			"aria-activedescendant",
			options[1].id
		);
		await expect(
			await within(options[0]).findByText("Weaving tools for the AT Protocol.")
		).toBeVisible();
		await expect(canvas.getByText("Showing 5 of 24")).toBeInTheDocument();
	}}
/>

<Story
	name="Search no results"
	args={{ accounts: [accounts[0]] }}
	parameters={{ auth: true }}
	play={async (context) => {
		await typeQuery("zzz-nothing")(context);
		const canvas = within(context.canvasElement);
		await expect(canvas.getByText('No results for "zzz-nothing"')).toBeInTheDocument();
		await expect(canvas.getByRole("link", { name: "Open search page" })).toHaveAttribute(
			"href",
			"/search?q=zzz-nothing"
		);
	}}
/>

<Story
	name="Search error"
	args={{ accounts: [accounts[0]] }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.type(canvas.getByRole("combobox", { name: "Search" }), "unreachable");
		await expect(
			await canvas.findByText("Unable to search repositories. Try again in a moment.")
		).toBeInTheDocument();
		await expect(canvas.getByRole("link", { name: "Open search page" })).toHaveAttribute(
			"href",
			"/search?q=unreachable"
		);
	}}
/>

<Story
	name="Search empty field"
	args={{ accounts: [accounts[0]] }}
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("combobox", { name: "Search" }));
		await expect(
			canvas.getByText("Search repositories by name, description, topic or website.")
		).toBeInTheDocument();
		await expect(canvas.getByRole("link", { name: "Open search page" })).toHaveAttribute(
			"href",
			"/search"
		);
	}}
/>
