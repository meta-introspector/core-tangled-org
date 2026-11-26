import { getContext } from "svelte";
import { MAX_ACCOUNTS, type AuthAccount } from "#lib/auth/accounts.ts";
import { createLoad } from "#lib/action.svelte.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { listUserOrganizations } from "#lib/api/organizations.ts";
import { didOf } from "#lib/api/syntax.ts";
import type { Auth } from "#lib/auth.svelte.ts";

export const ORG_ACCOUNTS_KEY = Symbol("orgAccounts");

export interface OrgAccounts {
	readonly accounts: readonly AuthAccount[];
	refresh: () => void;
}

export const createOrgAccounts = (auth: Auth, delegationDid: string): OrgAccounts => {
	const load = createLoad(async (): Promise<AuthAccount[]> => {
		const agent = auth.agent;
		const serviceDid = delegationDid ? didOf(delegationDid) : undefined;
		if (!agent || !serviceDid) return [];
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		const organizations = await listUserOrganizations(agent, ctx, serviceDid);
		return organizations.slice(0, MAX_ACCOUNTS).map(({ did, handle }) => ({
			did,
			handle,
			addedAt: 0
		}));
	});

	$effect(() => {
		if (auth.currentUser) void load.run();
	});

	return {
		get accounts() {
			return load.data ?? [];
		},
		refresh: () => void load.run()
	};
};

export const getOrgAccounts = (): OrgAccounts | undefined =>
	getContext<OrgAccounts | undefined>(ORG_ACCOUNTS_KEY);
