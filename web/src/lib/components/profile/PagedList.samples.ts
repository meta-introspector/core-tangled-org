import { person } from "#lib/components/profile/FollowCard.samples.ts";
import { entry } from "#lib/components/profile/StringCard.samples.ts";
import type {
	PersonData,
	RepoCardData,
	StarData,
	StringCardData
} from "#lib/components/profile/types.ts";
import { repo } from "#lib/components/repo/RepoCard.samples.ts";

export const repoRows = (count: number): RepoCardData[] =>
	Array.from({ length: count }, (_, index) => ({ ...repo, repoDid: `${repo.repoDid}${index}` }));

export const starRows = (count: number): StarData[] =>
	repoRows(count).map((starred) => ({
		kind: "repo",
		uri: starred.repoDid,
		createdAt: starred.createdAt,
		repo: starred
	}));

export const stringRows = (count: number): StringCardData[] =>
	Array.from({ length: count }, (_, index) => ({ ...entry, rkey: `${entry.rkey}${index}` }));

export const personRows = (count: number): PersonData[] =>
	Array.from({ length: count }, (_, index) => ({
		...person,
		did: `did:plc:sample${index}`,
		isSelf: false
	}));
