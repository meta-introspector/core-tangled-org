<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import type { Did } from "@atcute/lexicons/syntax";
	import type { AuthAccount } from "#lib/auth.svelte.ts";
	import AccountSelector from "#lib/components/auth/AccountSelector.svelte";
	import { mockAccounts } from "#storybook/MockAuth.svelte";

	const accounts: AuthAccount[] = [
		...mockAccounts
			.slice(0, 2)
			.map((account, index) => ({ ...account, did: account.did as Did, addedAt: index + 1 })),
		{ did: "did:plc:charlie" as Did, handle: "charlie.with.a.rather.long.handle", addedAt: 3 }
	];

	const { Story } = defineMeta({
		title: "Auth/AccountSelector",
		component: AccountSelector,
		tags: ["autodocs"]
	});
</script>

<script lang="ts">
	let switched = $state<string>(accounts[0].did);
</script>

<Story name="One account" asChild>
	<AccountSelector accounts={[accounts[0]]} value={accounts[0].did} label="Comment as" />
</Story>

<Story name="Disabled" asChild>
	<AccountSelector {accounts} value={accounts[1].did} label="Comment as" disabled />
</Story>

<Story
	name="Picking another account"
	asChild
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /comment as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /comment as bob/i })).toBeVisible()
		);
	}}
>
	<AccountSelector {accounts} bind:value={switched} label="Comment as" />
</Story>
