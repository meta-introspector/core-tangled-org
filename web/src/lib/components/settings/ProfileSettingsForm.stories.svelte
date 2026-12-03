<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, waitFor, within } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import ProfileSettingsForm from "#lib/components/settings/ProfileSettingsForm.svelte";
	import SettingsPanel from "#lib/components/settings/SettingsPanel.svelte";
	import type { SettingsNavItem } from "#lib/components/settings/SettingsNav.svelte";
	import User from "$icon/user-round";
	import Key from "$icon/key";
	import Mail from "$icon/mail";

	const identity = { did: "did:plc:alice", handle: "alice.test" } as const;
	const pds = "https://tranquil.example";
	const modern = ["alpha", "bravo", "charlie", "delta"].map((name) => ({
		uri: `at://did:plc:${name}/org.tangled.repo.manifest/self`,
		value: {
			declaration: { owner: identity.did, name },
			description: `the ${name} repository`,
			createdAt: "2026-08-01T00:00:00Z",
			...(name === "delta" ? { visibility: "private" } : {})
		}
	}));
	const legacyUri = `at://${identity.did}/sh.tangled.repo/legacy-one`;
	const repos = [
		...modern,
		{
			uri: legacyUri,
			value: {
				declaration: { owner: identity.did, name: "legacy-one" },
				description: "the legacy repository",
				createdAt: "2026-07-01T00:00:00Z"
			}
		}
	];
	const record: ProfileRecord = {
		$type: "org.tangled.actor.profile",
		description: "Social coding.",
		pronouns: "she/her",
		links: ["https://tangled.org/", "https://example.com/"],
		pinnedRepositories: ["did:plc:alpha", legacyUri as never, "did:plc:bravo"]
	};

	const navItems: SettingsNavItem[] = [
		{ id: "profile", label: "Profile", href: "/settings", icon: User },
		{ id: "keys", label: "Keys", href: "/settings/keys", icon: Key },
		{ id: "emails", label: "Emails", href: "/settings/emails", icon: Mail }
	];

	const installFetchMock = () =>
		installFetch((url, init) => {
			if (url.pathname === "/xrpc/blue.microcosm.identity.resolveMiniDoc")
				return Response.json({ ...identity, pds });
			if (url.pathname === "/xrpc/org.tangled.query.enrichResponse") {
				const body = JSON.parse(String(init?.body));
				const { dids, repos: uris }: { dids?: string[]; repos?: string[] } = body.params;
				const items = repos.filter((repo) =>
					dids
						? dids.some((did) => repo.uri.startsWith(`at://${did}/`))
						: !uris || uris.includes(repo.uri)
				);
				return Response.json({ output: { items, hits: items }, data: {} });
			}
			return undefined;
		});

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
		const order = () =>
			pinned.getAllByTestId("pinnedRepo").map((item) => item.getAttribute("data-key"));
		await waitFor(() => expect(pinned.getByText("legacy-one")).toBeVisible());
		await expect(pinned.getByText("alpha")).toBeVisible();
		await waitFor(() => expect(order()).toEqual(["did:plc:alpha", legacyUri, "did:plc:bravo"]));

		const [, legacy] = pinned.getAllByTestId("pinnedRepo");
		await userEvent.click(within(legacy).getByRole("button", { name: /Reorder legacy-one/ }));
		await userEvent.keyboard("{ArrowUp}");
		await waitFor(() => expect(order()).toEqual([legacyUri, "did:plc:alpha", "did:plc:bravo"]));

		await userEvent.click(pinned.getByRole("button", { name: "Unpin alpha" }));
		await waitFor(() => expect(order()).toEqual([legacyUri, "did:plc:bravo"]));
	}}
/>

<Story
	name="Picking a pin leaves private repositories out"
	play={async ({ canvas, userEvent }) => {
		await userEvent.click(await canvas.findByRole("button", { name: "Pin a repository" }));
		const body = within(document.body);
		const charlie = await body.findByRole("option", { name: /charlie/ });
		await waitFor(() => expect(charlie).toBeVisible());
		await expect(body.queryByRole("option", { name: /delta/ })).toBeNull();
	}}
/>

<Story
	name="Nothing filled in yet"
	args={{ profile: null }}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("textbox", { name: "Link 1" })).toHaveValue("");
		await expect(canvas.queryByRole("textbox", { name: "Link 2" })).not.toBeInTheDocument();
		await expect(canvas.getByRole("button", { name: "Pin a repository" })).toBeVisible();
		await expect(canvas.queryAllByTestId("pinnedRepo")).toHaveLength(0);
	}}
/>

<Story
	name="Bot account"
	args={{ onsave: fn(async () => {}) }}
	play={async ({ canvas, userEvent, args }) => {
		const bot = canvas.getByRole("switch", { name: "Bot account" });
		const layout = canvas.getByRole("switch", { name: "Organization layout" });
		await expect(bot).not.toBeChecked();
		await userEvent.click(bot);
		await userEvent.click(canvas.getAllByRole("button", { name: "Reset" })[0]);
		await expect(bot).not.toBeChecked();
		await userEvent.click(bot);
		await expect(layout).not.toBeChecked();
		await userEvent.click(canvas.getAllByRole("button", { name: "Save" })[0]);
		await expect(args.onsave).toHaveBeenCalledWith(
			expect.objectContaining({
				labels: { $type: "com.atproto.label.defs#selfLabels", values: [{ val: "bot" }] }
			})
		);
	}}
/>

<Story name="In the settings page">
	{#snippet template(args)}
		<div class="flex w-full flex-col items-center md:px-md md:pt-5xl md:pb-32">
			<div class="flex w-full max-w-300 flex-col">
				<SettingsPanel items={navItems} active="profile">
					<ProfileSettingsForm {...args} />
				</SettingsPanel>
			</div>
		</div>
	{/snippet}
</Story>
