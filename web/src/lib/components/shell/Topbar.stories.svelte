<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import type { Did } from "@atcute/lexicons/syntax";
	import type { AuthAccount } from "#lib/auth.svelte.ts";
	import Topbar from "#lib/components/shell/Topbar.svelte";
	import { mockAccounts } from "#storybook/MockAuth.svelte";

	const accounts: AuthAccount[] = mockAccounts
		.slice(0, 2)
		.map((account, index) => ({ ...account, did: account.did as Did, addedAt: index + 1 }));
	const user = { did: accounts[0].did, handle: accounts[0].handle };

	const { Story } = defineMeta({
		title: "Shell/Topbar",
		component: Topbar,
		tags: ["autodocs"],
		args: { variant: "app", user }
	});
</script>

<Story name="One account" args={{ accounts: [accounts[0]] }} />

<Story name="Signed out" args={{ variant: "marketing", user: null }} />

<Story name="Signed out app" args={{ user: null }} />

<Story name="Resolving session" args={{ user: null, loading: true }} />

<Story
	name="Switching account"
	args={{ accounts, onSwitchAccount: fn() }}
	play={async ({ canvasElement, args }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() => expect(args.onSwitchAccount).toHaveBeenCalledWith("did:plc:bob"));
	}}
/>
