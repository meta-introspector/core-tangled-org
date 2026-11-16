import ViewportFrame from "#lib/components/repo/pipelines/stories/ViewportFrame.svelte";

// storybook types a decorator as taking the story's own props, which the frame's don't
// match: `never` fits either slot
export const viewportFrame = (height?: string) =>
	(() => ({ Component: ViewportFrame, props: height ? { height } : {} })) as never;
