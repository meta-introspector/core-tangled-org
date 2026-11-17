<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import { serviceAuth } from "#storybook/respond.ts";
	import { clear as clearCache } from "#lib/api/cache.ts";
	import OrganizationsTab from "#lib/components/settings/tabs/OrganizationsTab.svelte";

	const OWNER_SCOPES =
		"atproto repo:* blob:*/* rpc:* identity:* account:*?action=manage transition:generic";
	const EDITOR_SCOPES = "atproto repo:*?action=create blob:*/* rpc:*";

	const accounts = [
		{
			did: "did:plc:organization-tangled",
			handle: "tangled.org",
			grantedAt: "2025-01-14T09:00:00.000Z",
			grantedScopes: OWNER_SCOPES
		},
		{
			did: "did:plc:organization-erin",
			handle: "erin.tngl.sh",
			grantedAt: "2025-03-02T09:00:00.000Z",
			grantedScopes: EDITOR_SCOPES
		}
	];

	const tranquilDid = "did:web:tranquil.example";

	const deletedRecords: { collection: string; rkey: string }[] = [];

	const respond = (pathname: string, init: RequestInit) => {
		if (pathname.includes("com.atproto.repo.getRecord")) {
			const rkey = decodeURIComponent(
				new URL(pathname, "https://pds.test").searchParams.get("rkey") ?? ""
			);
			return rkey === accounts[0].did
				? Response.json({
						uri: `at://did:plc:alice/org.tangled.graph.membership/${rkey}`,
						cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e",
						value: {
							$type: "org.tangled.graph.membership",
							createdAt: "2025-01-14T09:00:00.000Z"
						}
					})
				: Response.json({ error: "RecordNotFound" }, { status: 400 });
		}
		if (pathname.includes("com.atproto.repo.deleteRecord")) {
			const { collection, rkey } = JSON.parse(String(init.body)) as {
				collection: string;
				rkey: string;
			};
			deletedRecords.push({ collection, rkey });
			return Response.json({});
		}
		return serviceAuth(pathname);
	};

	const installFetchMock = ({ parameters }: { parameters: Record<string, unknown> }) => {
		clearCache();
		return installFetch((url) =>
			url.href === "https://tranquil.example/xrpc/_delegation.listControlledAccounts"
				? Response.json({ accounts: parameters.accounts ?? [] })
				: Response.json({ error: "NotFound" }, { status: 404 })
		);
	};

	const { Story } = defineMeta({
		title: "Settings/OrganizationsTab",
		component: OrganizationsTab,
		args: { delegationDid: tranquilDid },
		parameters: { auth: { respond }, accounts },
		beforeEach: installFetchMock
	});
</script>

<Story
	name="Search organizations"
	play={async ({ canvas, userEvent }) => {
		const search = canvas.getByRole("searchbox", { name: "Search organizations" });
		await waitFor(async () =>
			expect(canvas.getAllByRole("link", { name: /\.(org|sh)$/ })).toHaveLength(
				accounts.length
			)
		);
		await userEvent.type(search, "  TaNgLeD  ");
		await expect(canvas.getByRole("link", { name: "tangled.org" })).toHaveAttribute(
			"href",
			"/tangled.org"
		);
		await expect(canvas.queryByText("erin.tngl.sh")).not.toBeInTheDocument();
		await userEvent.clear(search);
		await userEvent.type(search, "no-such-organization");
		await expect(canvas.getByText("No organization matches your search")).toBeVisible();
		await userEvent.clear(search);
		for (const account of accounts) {
			await expect(canvas.getByRole("link", { name: account.handle })).toBeVisible();
		}
	}}
/>

<Story
	name="Roles and actions"
	play={async ({ canvas, userEvent }) => {
		const search = canvas.getByRole("searchbox", { name: "Search organizations" });
		await waitFor(async () => expect(canvas.getByText("tangled.org")).toBeVisible());
		await userEvent.type(search, "tangled.org");
		await expect(canvas.getByText("Owner", { exact: true })).toBeVisible();
		const settings = canvas.getByRole("link", { name: "Settings" });
		await expect(settings).toHaveAttribute("href", "/tangled.org?tab=settings");
		await expect(settings).toHaveClass("bg-transparent");
		await expect(canvas.queryByRole("button", { name: "Leave" })).not.toBeInTheDocument();
		await userEvent.clear(search);
		await userEvent.type(search, "erin.tngl.sh");
		await expect(canvas.getByText("Member", { exact: true })).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Settings" })).toHaveAttribute(
			"href",
			"/erin.tngl.sh?tab=settings"
		);
		const leave = canvas.getByRole("button", { name: "Leave" });
		await expect(leave).toHaveClass("bg-transparent", "text-foreground-danger");
		await userEvent.click(leave);
		const dialog = within(document.body).getByRole("dialog");
		await waitFor(() => expect(dialog).toBeVisible());
		await expect(within(dialog).getByText("Leave organization?")).toBeInTheDocument();
		await expect(
			within(dialog).getByText(/You will lose access to the repositories/)
		).toBeInTheDocument();
		await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
		await waitFor(() =>
			expect(within(document.body).queryByRole("dialog")).not.toBeInTheDocument()
		);
		await expect(canvas.getByText("erin.tngl.sh")).toBeVisible();
	}}
/>

<Story
	name="Public membership"
	play={async ({ canvas, userEvent }) => {
		deletedRecords.length = 0;
		await waitFor(async () =>
			expect(canvas.getAllByRole("switch", { name: "Public" })).toHaveLength(accounts.length)
		);
		const [tangled, erin] = canvas.getAllByRole("switch", { name: "Public" });
		await waitFor(async () => expect(tangled).toBeChecked());
		await expect(erin).not.toBeChecked();
		await userEvent.click(tangled);
		await waitFor(async () => expect(tangled).not.toBeChecked());
		await expect(deletedRecords).toEqual([
			{ collection: "org.tangled.graph.membership", rkey: accounts[0].did }
		]);
		await expect(canvas.queryByRole("alert")).not.toBeInTheDocument();
	}}
/>

<Story
	name="No organizations"
	parameters={{ accounts: [] }}
	play={async ({ canvas }) => {
		await waitFor(async () =>
			expect(canvas.getByText("You are not part of any organization yet")).toBeVisible()
		);
	}}
/>
