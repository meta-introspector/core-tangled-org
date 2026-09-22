<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import { clear as clearCache } from "$lib/api/cache";
	import OrganizationsTab from "$lib/components/settings/tabs/OrganizationsTab.svelte";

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
			did: "did:plc:organization-microcosm",
			handle: "microcosm.blue",
			grantedAt: "2025-03-02T09:00:00.000Z",
			grantedScopes: EDITOR_SCOPES
		}
	];

	const tranquilDid = "did:web:tranquil.example";

	const mintServiceAuth = (pathname: string) =>
		pathname.startsWith("/xrpc/com.atproto.server.getServiceAuth")
			? Response.json({ token: "service-jwt" })
			: Response.json({ error: "NotFound" }, { status: 404 });

	const installFetchMock = ({ parameters }: { parameters: Record<string, unknown> }) => {
		clearCache();
		const original = window.fetch;
		window.fetch = async (input) => {
			const url = new URL(String(input instanceof Request ? input.url : input));
			if (url.href === "https://tranquil.example/xrpc/_delegation.listControlledAccounts")
				return Response.json({ accounts: parameters.accounts ?? [] });
			return Response.json({ error: "NotFound" }, { status: 404 });
		};
		return () => {
			window.fetch = original;
		};
	};

	const { Story } = defineMeta({
		title: "Settings/OrganizationsTab",
		component: OrganizationsTab,
		args: { delegationDid: tranquilDid },
		parameters: { auth: { respond: mintServiceAuth }, accounts },
		beforeEach: installFetchMock
	});
</script>

<Story
	name="Search organizations"
	play={async ({ canvas, userEvent }) => {
		const search = canvas.getByRole("searchbox", { name: "Search organizations" });
		await waitFor(async () =>
			expect(canvas.getAllByRole("button", { name: /More actions for/ })).toHaveLength(
				accounts.length
			)
		);
		await userEvent.type(search, "  TaNgLeD  ");
		await expect(canvas.getByText("tangled.org")).toBeVisible();
		await expect(canvas.getAllByRole("button", { name: /More actions for/ })).toHaveLength(1);
		await userEvent.clear(search);
		await userEvent.type(search, "no-such-organization");
		await expect(canvas.getByText("No organization matches your search")).toBeVisible();
		await expect(
			canvas.queryByRole("button", { name: /More actions for/ })
		).not.toBeInTheDocument();
		await userEvent.clear(search);
		for (const account of accounts) {
			await expect(canvas.getByText(account.handle)).toBeVisible();
		}
	}}
/>

<Story
	name="Role tags and actions"
	play={async ({ canvas, userEvent }) => {
		const search = canvas.getByRole("searchbox", { name: "Search organizations" });
		await waitFor(async () => expect(canvas.getByText("tangled.org")).toBeVisible());
		await userEvent.type(search, "tangled.org");
		const owner = canvas.getByText("Owner", { exact: true });
		await expect(owner).toHaveClass("bg-background-inset");
		await expect(owner.querySelector('svg[aria-hidden="true"]')).toBeInTheDocument();
		const settings = canvas.getByRole("link", { name: "Settings" });
		await expect(settings).toHaveAttribute("href", "/tangled.org/settings");
		await expect(settings).toHaveClass("bg-transparent", "border-transparent");
		await userEvent.clear(search);
		await userEvent.type(search, "microcosm.blue");
		const member = canvas.getByText("Member", { exact: true });
		await expect(member).toHaveClass("bg-background-inset");
		await expect(member.querySelector('svg[aria-hidden="true"]')).toBeInTheDocument();
		await expect(canvas.queryByRole("link", { name: "Settings" })).not.toBeInTheDocument();
		await userEvent.click(
			canvas.getByRole("button", { name: "More actions for microcosm.blue" })
		);
		const leave = await canvas.findByRole("menuitem", { name: "Leave" });
		await expect(leave).toHaveClass("text-foreground-danger");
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
