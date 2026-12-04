export const previewPages = {
	dashboard: { label: "Dashboard", path: "/timeline" },
	repository: { label: "Repository", path: "/garden.example/hello" },
	issue: { label: "Issue", path: "/garden.example/hello/issues/42" },
	pull: { label: "Pull request", path: "/garden.example/hello/pulls/43" },
	profile: { label: "User profile", path: "/garden.example" }
} as const;

export type PreviewPage = keyof typeof previewPages;
export const pageChoices = Object.keys(previewPages) as PreviewPage[];

export function previewDestination(href: string, origin: string): PreviewPage | undefined {
	const url = URL.parse(href, origin);
	if (!url || url.origin !== origin) return;
	const path = url.pathname.replace(/\/$/, "");
	if (!path) return "dashboard";
	const exact = pageChoices.find((view) => previewPages[view].path === path);
	if (exact === "profile" && url.search) return;
	if (exact) return exact;
	const repo = previewPages.repository.path;
	if (path === `${repo}/issues`) return "issue";
	if (path === `${repo}/pulls` || path.startsWith(`${previewPages.pull.path}/`)) return "pull";
}
