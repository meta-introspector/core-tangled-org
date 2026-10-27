import { defaultConfig } from "tailwind-variants";

defaultConfig.twMergeConfig = {
	extend: {
		theme: {
			spacing: [
				"none",
				"3xs",
				"2xs",
				"xs",
				"sm",
				"md",
				"lg",
				"xl",
				"2xl",
				"3xl",
				"4xl",
				"5xl",
				"word"
			],
			container: ["compact", "narrow", "medium", "wide", "page", "hero"],
			ease: ["out-strong", "spring"]
		}
	}
};
