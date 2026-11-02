import type { OrganizationMember } from "#lib/api/orgMembers.ts";

export const sampleMembers: OrganizationMember[] = [
	{
		did: "did:plc:samplememberone",
		handle: "alice.tangled.sh",
		role: "owner",
		grantedAt: "2026-07-28T09:00:00Z"
	},
	{
		did: "did:plc:samplemembertwo",
		handle: "bob.tangled.sh",
		role: "member",
		grantedAt: "2026-07-28T09:00:00Z"
	},
	{
		did: "did:plc:samplememberthree",
		handle: "carol.tangled.sh",
		role: "member",
		grantedAt: "2026-07-28T09:00:00Z"
	}
];
