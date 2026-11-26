import type { Did } from "@atcute/lexicons/syntax";
import { createLoad } from "#lib/action.svelte.ts";
import { listOrganizationMembers } from "#lib/api/orgMembers.ts";
import type { Auth } from "#lib/auth.svelte.ts";
import { getOrgAccounts } from "#lib/orgAccounts.svelte.ts";

export const orgMembersOf = (repo: () => { ownerDid: Did }, auth: Auth) => {
	const ownerDid = $derived(repo().ownerDid);
	const orgDid = $derived(
		getOrgAccounts()?.accounts.some((account) => account.did === ownerDid)
			? ownerDid
			: undefined
	);

	const members = createLoad(async () => {
		const agent = auth.agent;
		if (!agent || !orgDid) return undefined;
		return listOrganizationMembers(agent, orgDid).catch(() => undefined);
	});

	const memberDids = $derived(
		members.data ? new Set(members.data.members.map((member) => member.did)) : undefined
	);

	return {
		get orgDid() {
			return orgDid;
		},
		get members() {
			return members;
		},
		get memberDids() {
			return memberDids;
		}
	};
};
