import type { StoryContext } from "@storybook/addon-svelte-csf";

// the play functions here read the canvas helpers and never the story arguments, so the
// args type is empty and not an open dictionary
type NoArgs = Record<string, never>;

/** The slice of a storybook play context the stories in this repo destructure. */
export type PlayContext = Pick<StoryContext<NoArgs>, "canvas" | "canvasElement" | "userEvent">;
