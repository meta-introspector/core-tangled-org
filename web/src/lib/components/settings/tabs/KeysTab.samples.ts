import type { ListedRecord, PublicKeyRecord } from "#lib/api/settings.ts";

const key = (rkey: string, name: string): ListedRecord<PublicKeyRecord> => ({
	rkey,
	uri: `at://did:plc:sample/org.tangled.key.sshKey/${rkey}`,
	value: {
		$type: "org.tangled.key.sshKey",
		name,
		publicKey: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGsampleKeyMaterialForTheSkeleton",
		createdAt: "2026-07-28T09:00:00Z"
	}
});

export const sampleKeys = {
	keys: [key("3k1", "laptop"), key("3k2", "workstation")],
	fingerprints: {
		"3k1": "SHA256:mhX0DFy4Ax6Ss7mYJvQOu1e9wXvwvjd0yR4KqJ3q2bE",
		"3k2": "SHA256:Zq4pP3eHjJ1rD0cVf9WbT6oA2nL8sK5uM7yX1gC4hQw"
	}
};
