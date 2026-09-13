import { getSharedHighlighter, registerCustomCSSVariableTheme } from "@pierre/diffs";

// separate from pierre so a markdown page with no code doesn't load the diff renderer

export const SYNTAX_THEME_NAME = "tangled";

registerCustomCSSVariableTheme(SYNTAX_THEME_NAME, {
	background: "#ffffff",
	foreground: "#4c4f69"
});

export { getSharedHighlighter };
