export const PRIVATE_REPOS = "private-repos";

export const hasPrivateRepos = (data: { featurePreviews?: readonly string[] }): boolean =>
	data.featurePreviews?.includes(PRIVATE_REPOS) ?? false;
