// the workflow run page hands its log pane the viewport, so the page itself never scrolls
export const fillsViewport = (routeId: string | null | undefined) =>
	(routeId ?? "").includes("/pipelines/[pipeline]/workflow/");
