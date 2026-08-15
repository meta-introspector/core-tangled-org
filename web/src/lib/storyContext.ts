import type { StoryContext } from "@storybook/addon-svelte-csf";

// our play functions read the canvas helpers, never the story's args, so the args bag is
// empty rather than an open dictionary
type NoArgs = Record<string, never>;

/** The slice of a storybook play context the stories in this repo destructure. */
export type PlayContext = Pick<StoryContext<NoArgs>, "canvas" | "canvasElement" | "userEvent">;
