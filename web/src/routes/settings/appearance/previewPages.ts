export const previewPages = {
	dashboard: "Dashboard",
	repository: "Repository",
	issue: "Issue",
	pull: "Pull request",
	profile: "User profile"
} as const;

export type PreviewPage = keyof typeof previewPages;
export const pageChoices = Object.keys(previewPages) as PreviewPage[];

export function previewDestination(href: string, origin: string): PreviewPage | undefined {
	const url = URL.parse(href, origin);
	if (!url || url.origin !== origin) return;
	const path = url.pathname.replace(/\/$/, "");
	if (!path || path === "/timeline") return "dashboard";
	if (path === "/garden.example" && !url.search) return "profile";
	const repo = "/garden.example/hello";
	if (path === repo) return "repository";
	if (path === `${repo}/issues` || path === `${repo}/issues/42`) return "issue";
	if (
		path === `${repo}/pulls` ||
		path === `${repo}/pulls/43` ||
		path.startsWith(`${repo}/pulls/43/`)
	)
		return "pull";
}
