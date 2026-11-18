import type { Did } from "@atcute/lexicons/syntax";
import { error, redirect } from "@sveltejs/kit";
import { accessFor, type RepoAccess } from "#lib/api/access.ts";
import { createBobbinClient } from "#lib/api/client.ts";
import { settle } from "#lib/api/load.ts";
import { viewerOwnsOrganization } from "#lib/api/organizations.ts";
import { getRepo } from "#lib/api/records.ts";
import { type Auth, authFor } from "#lib/auth.svelte.ts";
import { loginWithReturn } from "#lib/auth/guards.ts";
import type { LayoutLoad } from "./$types";

// org ownership is only known to the browser oauth session
export const ssr = false;

const ownsOrganization = async (
	auth: Auth,
	viewerDid: string | undefined,
	orgDid: string,
	serviceDid: string
): Promise<boolean> => {
	if (!viewerDid || !serviceDid || viewerDid === orgDid) return false;
	try {
		const agent = await auth.agentFor(viewerDid as Did, { relogin: false });
		return await viewerOwnsOrganization(agent, serviceDid, orgDid);
	} catch {
		return false;
	}
};

export const load: LayoutLoad = async (event) => {
	const parent = await event.parent();
	const ctx = createBobbinClient({
		serviceUrl: parent.publicConfig.bobbinUrl,
		fetch: event.fetch
	});

	const resolved = Promise.resolve(parent.repo).then(async (repo) => ({
		repo,
		record: await getRepo(ctx, repo.uri)
	}));
	// handled early so a guard refusal cannot surface an unhandled rejection
	resolved.catch(() => {});

	let access: RepoAccess = await parent.viewerAccess;
	let actAs: Did | null = null;
	if (!access.canAdminister) {
		const { ownerDid } = await parent.repo;
		const auth = authFor(parent.publicConfig.bobbinUrl, parent.auth);
		if (
			await ownsOrganization(
				auth,
				parent.auth?.did,
				ownerDid,
				parent.publicConfig.delegationDid
			)
		) {
			access = accessFor("owner");
			actAs = ownerDid as Did;
		}
	}
	if (!access.canPush) {
		if (!parent.auth) {
			redirect(302, loginWithReturn(event.url.pathname + event.url.search));
		}
		error(403, "You need push access to this repository to change its settings");
	}

	const { repo, record } = await resolved;
	return settle({
		access,
		actAs,
		repo,
		record
	});
};
