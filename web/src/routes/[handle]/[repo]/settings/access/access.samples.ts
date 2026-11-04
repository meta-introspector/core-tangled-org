import type { CollaboratorView } from "#lib/api/collaborators.ts";

export const sampleCollaborators: CollaboratorView[] = [
	{ did: "did:plc:owner", handle: "alice.test", standing: "owner" },
	{ did: "did:plc:bob", handle: "bob.tngl.sh", standing: "collaborator" },
	{ did: "did:plc:carol", handle: "carol.tngl.sh", standing: "collaborator" }
];
