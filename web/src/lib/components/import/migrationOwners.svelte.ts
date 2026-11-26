import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getAuth, type AgentOptions, type AuthAccount } from "#lib/auth.svelte.ts";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { listUserOrganizations, type UserOrganization } from "#lib/api/organizations.ts";
import { didOf } from "#lib/api/syntax.ts";

export const createMigrationOwners = (delegationDid: () => string | undefined) => {
	const auth = getAuth();
	const user = $derived(auth.currentUser);
	let organizations = $state<UserOrganization[]>([]);
	let targetDid = $state<Did | null>(null);

	$effect(() => {
		const did = user?.did;
		const serviceDid = delegationDid();
		let current = true;
		organizations = [];
		if (did && serviceDid) {
			void auth
				.agentFor(did, { relogin: false })
				.then((agent) =>
					listUserOrganizations(
						agent,
						createBobbinClient({ serviceUrl: auth.bobbinUrl }),
						didOf(serviceDid)
					)
				)
				.then((orgs) => {
					if (current) organizations = orgs;
				})
				.catch(() => {});
		}
		return () => {
			current = false;
		};
	});

	const owners = $derived<AuthAccount[]>(
		user
			? [
					{ did: user.did, handle: user.handle, addedAt: 0 },
					...organizations.map((org) => ({
						did: org.did,
						handle: org.handle,
						addedAt: Date.parse(org.joinedAt) / 1000
					}))
				]
			: []
	);
	const target = $derived(owners.find((owner) => owner.did === targetDid) ?? owners[0]);
	const targetIsOrg = $derived(!!target && !!user && target.did !== user.did);

	const agentFor = async (did: Did, agentOptions?: AgentOptions): Promise<OAuthUserAgent> => {
		if (!user) throw new Error("Sign in to continue.");
		if (did === user.did) return auth.agentFor(did, agentOptions);
		return getOrCreateDelegatedSession(await auth.agentFor(user.did, agentOptions), did);
	};

	return {
		get organizations() {
			return organizations;
		},
		get owners() {
			return owners;
		},
		get target() {
			return target;
		},
		get selected() {
			return targetDid;
		},
		get targetIsOrg() {
			return targetIsOrg;
		},
		select(did: Did) {
			targetDid = did;
		},
		agentFor
	};
};
