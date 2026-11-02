import type { StoryContext } from "@storybook/addon-svelte-csf";

type Context = StoryContext<Record<string, unknown>>;

export type PlayContext<K extends keyof Context = "canvas"> = Pick<Context, K>;
