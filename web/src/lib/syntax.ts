import { registerCustomCSSVariableTheme, registerCustomLanguage } from "@pierre/diffs";

// separate from pierre so a markdown page with no code doesn't load the diff renderer

export const SYNTAX_THEME_NAME = "tangled";

registerCustomCSSVariableTheme(SYNTAX_THEME_NAME, {
	background: "#ffffff",
	foreground: "#4c4f69"
});

registerCustomLanguage("janet", () => import("#lib/syntax/janet.ts"), ["janet"]);

export { getSharedHighlighter } from "@pierre/diffs";
