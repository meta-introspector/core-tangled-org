import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
import type { BobbinContext } from "#lib/api/client.ts";
import { collect } from "#lib/api/pagination.ts";
import { fetchReposPage } from "#lib/components/profile/pages.ts";
import type { RepoCardData } from "#lib/components/profile/types.ts";
import { getRepoByRepoDid } from "#lib/api/records.ts";
import { addCollaborator, removeCollaborator } from "#lib/api/repoSettings.ts";
import {
	deleteMemberRecord,
	membershipRoleOf,
	putMemberRecord,
	reconcileMemberRecords,
	type MembershipRole
} from "#lib/api/membership.ts";
import { didOf } from "#lib/api/syntax.ts";
import { didFromUri } from "#lib/api/uri.ts";
import {
	addController,
	getScopePresets,
	listControllers,
	removeController
} from "#lib/api/tranquil.ts";

export interface OrganizationMember {
	did: Did;
	handle?: string;
	role: MembershipRole;
	grantedAt: string;
}

export const listOrganizationMembers = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did
): Promise<OrganizationMember[]> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	const controllers = await listControllers(orgAgent);
	await reconcileMemberRecords(orgAgent, controllers).catch(() => undefined);
	return controllers
		.filter((controller) => controller.isActive)
		.map((controller) => ({
			did: controller.did,
			handle: controller.handle,
			role: membershipRoleOf(controller.grantedScopes),
			grantedAt: controller.grantedAt
		}));
};

export interface MemberCollaboration {
	repoDid: Did;
	name: string;
	knot: string;
	description?: string;
	language?: string;
}

export const listMemberCollaborations = async (
	ctx: BobbinContext,
	orgDid: Did,
	memberDid: Did
): Promise<MemberCollaboration[]> => {
	const repos = await collect(ctx, "org.tangled.repo.listRepos", { subject: orgDid, limit: 100 });
	const found = await Promise.all(
		repos.map(async (item): Promise<MemberCollaboration | null> => {
			const repoDid = didFromUri(item.uri);
			const collaborators = await collect(ctx, "org.tangled.repo.listCollaborators", {
				subject: repoDid,
				limit: 100
			});
			if (!collaborators.some((collaborator) => collaborator.subject === memberDid))
				return null;
			const repo = await getRepoByRepoDid(ctx, repoDid);
			if (!repo.knot) return null;
			return { repoDid, name: repo.value.declaration.name, knot: repo.knot };
		})
	);
	return found.filter((collaboration) => collaboration !== null);
};

export const inviteOrganizationMembers = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	dids: readonly Did[],
	repos: readonly MemberCollaboration[] = []
): Promise<MemberCollaboration[]> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	const editor = (await getScopePresets(orgAgent)).find((preset) => preset.name === "editor");
	if (!editor) throw new Error("The organization's PDS does not offer an editor role.");
	for (const did of dids) {
		await addController(orgAgent, { controllerDid: did, grantedScopes: editor.scopes });
	}
	const role = membershipRoleOf(editor.scopes);
	await Promise.all(
		dids.map((did) => putMemberRecord(orgAgent, didOf(did), role).catch(() => undefined))
	);
	const results = await Promise.all(
		repos.map(async (repo) => {
			const failed = await addCollaborators(orgAgent, repo.knot, repo.repoDid, dids);
			return failed.length > 0 ? [repo] : [];
		})
	);
	return results.flat();
};

const REPO_PAGE_LIMIT = 100;

export const listOrganizationRepos = async (
	ctx: BobbinContext,
	orgDid: Did,
	handle: string
): Promise<MemberCollaboration[]> => {
	const cards: RepoCardData[] = [];
	for (let offset = 0; ; offset += REPO_PAGE_LIMIT) {
		const page = await fetchReposPage(ctx, {
			did: orgDid,
			handle,
			offset,
			limit: REPO_PAGE_LIMIT
		});
		cards.push(...page.items);
		if (!page.cursor || page.items.length === 0) break;
	}
	const repos = await Promise.all(
		cards.map(async (card): Promise<MemberCollaboration | null> => {
			if (!card.repoDid) return null;
			const view = await getRepoByRepoDid(ctx, card.repoDid).catch(() => null);
			if (!view?.knot) return null;
			return {
				repoDid: card.repoDid as Did,
				name: card.name,
				knot: view.knot,
				description: card.description,
				language: card.language
			};
		})
	);
	return repos.filter((repo) => repo !== null);
};

// remove the member first, then each grant; a failed grant comes back to the caller
export const removeOrganizationMember = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did,
	memberDid: Did,
	collaborations: readonly MemberCollaboration[] = []
): Promise<MemberCollaboration[]> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	await removeController(orgAgent, memberDid);
	await deleteMemberRecord(orgAgent, didOf(memberDid)).catch(() => undefined);
	const failed: MemberCollaboration[] = [];
	for (const collaboration of collaborations) {
		await removeCollaborator(
			orgAgent,
			collaboration.knot,
			collaboration.repoDid,
			memberDid
		).catch(() => failed.push(collaboration));
	}
	return failed;
};

export const addCollaborators = async (
	orgAgent: OAuthUserAgent,
	knot: string,
	repoDid: Did,
	dids: readonly Did[]
): Promise<Did[]> => {
	const targets = dids.filter((did) => did !== orgAgent.sub);
	const results = await Promise.allSettled(
		targets.map((did) => addCollaborator(orgAgent, knot, repoDid, did))
	);
	return targets.filter((_, index) => results[index]?.status === "rejected");
};
