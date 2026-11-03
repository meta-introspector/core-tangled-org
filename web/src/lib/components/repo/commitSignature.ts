export interface VerifiedSignature {
	fingerprint?: string;
	committer?: string;
}

const FAKE = import.meta.env.MODE === "development";
const DEV_FINGERPRINT = "SHA256:nl3punQPD868Sq8Stum715YJLLlFFcWmV0oBprNGyes";

export const verifiedSignature = (commit: {
	signature?: "verified" | "unverified";
	signatureFingerprint?: string;
	committerHandle?: string;
	committerName?: string;
}): VerifiedSignature | undefined => {
	if (commit.signature !== "verified" && !FAKE) return undefined;
	return {
		fingerprint: commit.signatureFingerprint ?? (FAKE ? DEV_FINGERPRINT : undefined),
		committer: commit.committerHandle ?? commit.committerName
	};
};
