<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import ProfileSettingsForm from "#lib/components/settings/ProfileSettingsForm.svelte";

	const identity = { did: "did:plc:alice", handle: "alice.test" };
	const pds = "https://tranquil.example";
	const repos = ["alpha", "bravo", "charlie", "delta"].map((name) => ({
		uri: `at://did:plc:${name}/org.tangled.repo.manifest/self`,
		value: {
			declaration: { owner: identity.did, name },
			description: `the ${name} repository`,
			createdAt: "2026-08-01T00:00:00Z"
		}
	}));
	const record: ProfileRecord = {
		$type: "org.tangled.actor.profile",
		description: "Social coding.",
		pronouns: "she/her",
		links: ["https://tangled.org/", "https://example.com/"],
		pinnedRepositories: ["did:plc:alpha", "did:plc:bravo"]
	};

	const installFetchMock = () => {
		const original = window.fetch;
		window.fetch = async (input, init) => {
			const url = new URL(String(input instanceof Request ? input.url : input));
			if (url.pathname === "/xrpc/blue.microcosm.identity.resolveMiniDoc")
				return Response.json({ ...identity, pds });
			if (url.pathname === "/xrpc/org.tangled.query.enrichResponse") {
				const body = JSON.parse(String(init?.body));
				const dids: string[] | undefined = body.params.dids;
				const items = repos.filter(
					(repo) => !dids || dids.some((did) => repo.uri.includes(did))
				);
				return Response.json({ output: { items, hits: items }, data: {} });
			}
			return original(input, init);
		};
		return () => {
			window.fetch = original;
		};
	};

	const { Story } = defineMeta({
		title: "Settings/ProfileSettingsForm",
		component: ProfileSettingsForm,
		args: {
			...identity,
			profile: record,
			avatarHref: "/settings/profile/avatar",
			onsave: async () => {}
		},
		parameters: { auth: true, layout: "fullscreen" },
		beforeEach: installFetchMock
	});
</script>

<Story
	name="Filled links and pinned repositories"
	play={async ({ canvas, userEvent }) => {
		await expect(canvas.getByRole("textbox", { name: "Link 1" })).toHaveValue(
			record.links?.[0]
		);
		await expect(canvas.getByRole("textbox", { name: "Link 2" })).toHaveValue(
			record.links?.[1]
		);
		const spare = canvas.getByRole("textbox", { name: "Link 3" });
		await expect(spare).toHaveValue("");
		await expect(canvas.queryByRole("textbox", { name: "Link 4" })).not.toBeInTheDocument();

		await userEvent.type(spare, "example.org");
		await expect(await canvas.findByRole("textbox", { name: "Link 4" })).toHaveValue("");

		const pinned = within(await canvas.findByRole("list", { name: "Pinned repositories" }));
		await waitFor(() => expect(pinned.getAllByTestId("pinnedRepo")).toHaveLength(2));
		await waitFor(() => expect(pinned.getByText("alpha")).toBeVisible());

		const [first, second] = pinned.getAllByTestId("pinnedRepo");
		await userEvent.click(within(second).getByRole("button", { name: /Reorder bravo/ }));
		await userEvent.keyboard("{ArrowUp}");
		await expect(pinned.getAllByTestId("pinnedRepo")[0]).toHaveAttribute(
			"data-key",
			"did:plc:bravo"
		);
		await expect(first).toBeInTheDocument();

		await userEvent.click(pinned.getByRole("button", { name: "Unpin alpha" }));
		await expect(pinned.getAllByTestId("pinnedRepo")).toHaveLength(1);
	}}
/>

<Story
	name="Nothing filled in yet"
	args={{ profile: null }}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("textbox", { name: "Link 1" })).toHaveValue("");
		await expect(canvas.queryByRole("textbox", { name: "Link 2" })).not.toBeInTheDocument();
		await expect(canvas.getByText(/Nothing pinned/)).toBeVisible();
	}}
/>
