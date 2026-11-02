import type { UserOrganization } from "#lib/api/organizations.ts";

export const sampleOrganizations: UserOrganization[] = [
	{
		did: "did:plc:sampleorgone",
		handle: "tangled.org",
		role: "owner",
		joinedAt: "2026-07-28T09:00:00Z"
	},
	{
		did: "did:plc:sampleorgtwo",
		handle: "example.org",
		role: "member",
		joinedAt: "2026-07-28T09:00:00Z"
	}
];
