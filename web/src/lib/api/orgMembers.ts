import type { ActorIdentifier, Did } from "@atcute/lexicons/syntax";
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
	listMemberRecords,
	membershipRoleOf,
	putMemberRecord,
	type MembershipRole
} from "#lib/api/membership.ts";
import { datetimeOf, didOf, knotOf, type Datetime, type KnotOrigin } from "#lib/api/syntax.ts";
import { didFromUri } from "#lib/api/uri.ts";
import {
	addController,
	getScopePresets,
	listControllers,
	removeController,
	type ControllerInfo
} from "#lib/api/tranquil.ts";

export interface OrganizationMember {
	did: Did;
	handle?: string;
	role: MembershipRole;
	grantedAt: Datetime;
}

export interface OrganizationMemberList {
	members: OrganizationMember[];
	controllers: ControllerInfo[];
	published?: boolean;
}

export const listOrganizationMembers = async (
	controllerAgent: OAuthUserAgent,
	orgDid: Did
): Promise<OrganizationMemberList> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	const controllers = await listControllers(orgAgent);
	const members = controllers
		.filter((controller) => controller.isActive)
		.map((controller) => ({
			did: didOf(controller.did),
			handle: controller.handle,
			role: membershipRoleOf(controller.grantedScopes),
			grantedAt: datetimeOf(controller.grantedAt)
		}));
	const records = await listMemberRecords(orgAgent).catch(() => undefined);
	const liveDids = new Set(members.map((member) => member.did));
	await Promise.allSettled(
		(records ?? [])
			.filter((record) => !liveDids.has(record.memberDid))
			.map((record) => deleteMemberRecord(orgAgent, record.memberDid))
	);
	return {
		members,
		controllers,
		published: records?.some((record) => liveDids.has(record.memberDid))
	};
};

export interface MemberCollaboration {
	repoDid: Did;
	name: string;
	knot: KnotOrigin;
	description?: string;
	language?: string;
}

export const listMemberCollaborations = async (
	ctx: BobbinContext,
	orgDid: Did,
	orgHandle: ActorIdentifier,
	memberDid: Did
): Promise<MemberCollaboration[]> => {
	try {
		const repos = await collect(ctx, "org.tangled.repo.listRepos", {
			subject: orgDid,
			limit: 100
		});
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
				return { repoDid, name: repo.value.declaration.name, knot: knotOf(repo.knot) };
			})
		);
		return found.filter((collaboration) => collaboration !== null);
	} catch (cause) {
		throw new Error(`Couldn't check your collaborator repositories on ${orgHandle}.`, {
			cause
		});
	}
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
	const records = await listMemberRecords(orgAgent).catch(() => []);
	for (const did of dids) {
		await addController(orgAgent, { controllerDid: did, grantedScopes: editor.scopes });
	}
	const role = membershipRoleOf(editor.scopes);
	if (records.length > 0) {
		await Promise.all(
			dids.map((did) => putMemberRecord(orgAgent, didOf(did), role).catch(() => undefined))
		);
	}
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
	handle: ActorIdentifier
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
				repoDid: didOf(card.repoDid),
				name: card.name,
				knot: knotOf(view.knot),
				description: card.description,
				language: card.language
			};
		})
	);
	return repos.filter((repo) => repo !== null);
};

export const revokeMemberCollaborations = async (
	orgAgent: OAuthUserAgent,
	ctx: BobbinContext,
	orgDid: Did,
	orgHandle: ActorIdentifier,
	memberDid: Did
): Promise<MemberCollaboration[]> => {
	const held = await listMemberCollaborations(ctx, orgDid, orgHandle, memberDid);
	return (
		await Promise.all(
			held.map((collaboration) =>
				removeCollaborator(
					orgAgent,
					collaboration.knot,
					collaboration.repoDid,
					memberDid
				).then(
					() => null,
					() => collaboration
				)
			)
		)
	).filter((collaboration) => collaboration !== null);
};

export const removeOrganizationMember = async (
	controllerAgent: OAuthUserAgent,
	ctx: BobbinContext,
	orgDid: Did,
	orgHandle: ActorIdentifier,
	memberDid: Did,
	revoke: boolean
): Promise<{ failedCollaborations: MemberCollaboration[]; recordDeleted: boolean }> => {
	const orgAgent = await getOrCreateDelegatedSession(controllerAgent, orgDid);
	await removeController(orgAgent, memberDid);
	const recordDeleted = await deleteMemberRecord(orgAgent, didOf(memberDid)).then(
		() => true,
		() => false
	);
	if (!revoke) return { failedCollaborations: [], recordDeleted };
	const failedCollaborations = await revokeMemberCollaborations(
		orgAgent,
		ctx,
		orgDid,
		orgHandle,
		memberDid
	);
	return { failedCollaborations, recordDeleted };
};

export const addCollaborators = async (
	orgAgent: OAuthUserAgent,
	knot: KnotOrigin,
	repoDid: Did,
	dids: readonly Did[]
): Promise<Did[]> => {
	const targets = dids.filter((did) => did !== orgAgent.sub);
	const results = await Promise.allSettled(
		targets.map((did) => addCollaborator(orgAgent, knot, repoDid, did))
	);
	return targets.filter((_, index) => results[index]?.status === "rejected");
};
