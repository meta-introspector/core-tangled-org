export interface VerifiedSignature {
	fingerprint?: string;
	committer?: string;
}

export const verifiedSignature = (commit: {
	signature?: "verified" | "unverified";
	signatureFingerprint?: string;
	committerHandle?: string;
	committerName?: string;
}): VerifiedSignature | undefined =>
	commit.signature === "verified"
		? {
				fingerprint: commit.signatureFingerprint,
				committer: commit.committerHandle ?? commit.committerName
			}
		: undefined;

const signOffLine = /^signed-off-by:/i;

export const isSignOffOnly = (body: string): boolean => {
	const lines = body
		.split("\n")
		.map((line) => line.trim())
		.filter(Boolean);
	return lines.length > 0 && lines.every((line) => signOffLine.test(line));
};
