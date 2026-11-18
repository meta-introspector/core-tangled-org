import type { Component } from "svelte";
import type { SvelteHTMLElements } from "svelte/elements";
import Bold from "$icon/bold";
import Code from "$icon/code";
import Heading1 from "$icon/heading-1";
import Heading2 from "$icon/heading-2";
import Heading3 from "$icon/heading-3";
import Image from "$icon/image";
import Italic from "$icon/italic";
import Link from "$icon/link";
import List from "$icon/list";
import ListOrdered from "$icon/list-ordered";
import ListTodo from "$icon/list-todo";
import SeparatorHorizontal from "$icon/separator-horizontal";
import SquareCode from "$icon/square-code";
import Strikethrough from "$icon/strikethrough";
import Table from "$icon/table";
import TextQuote from "$icon/text-quote";
import {
	code,
	codeBlock,
	heading,
	image,
	link,
	list,
	quote,
	separator,
	table,
	wrap,
	type Edit,
	type Selection
} from "#lib/components/ui/markdownFormat.ts";

export interface Tool {
	label: string;
	icon: Component<SvelteHTMLElements["svg"]>;
	format: (selection: Selection) => Edit;
	key?: string;
	shift?: boolean;
	pick?: boolean;
	aliases?: string[];
}

const IMAGE: Tool = { label: "Image", icon: Image, format: image, pick: true };

export const INLINE_TOOLS: Tool[] = [
	{ label: "Bold", icon: Bold, key: "b", format: (s) => wrap(s, "**") },
	{ label: "Italic", icon: Italic, key: "i", format: (s) => wrap(s, "_") },
	{
		label: "Strikethrough",
		icon: Strikethrough,
		key: "x",
		shift: true,
		format: (s) => wrap(s, "~~")
	},
	{ label: "Code", icon: Code, key: "e", format: code },
	{ label: "Link", icon: Link, key: "k", format: link },
	IMAGE
];

export const SELECTION_TOOLS = INLINE_TOOLS.filter((tool) => !tool.pick);

export const BLOCK_TOOLS: Tool[] = [
	{ label: "Code block", icon: SquareCode, format: codeBlock, aliases: ["pre", "fence"] },
	{ label: "Table", icon: Table, format: table },
	{
		label: "Separator",
		icon: SeparatorHorizontal,
		format: separator,
		aliases: ["divider", "hr", "rule"]
	}
];

export const LIST_TOOLS: Tool[] = [
	{
		label: "Bulleted list",
		icon: List,
		format: (s) => list(s, "bullet"),
		aliases: ["ul", "unordered"]
	},
	{
		label: "Numbered list",
		icon: ListOrdered,
		format: (s) => list(s, "ordered"),
		aliases: ["ol", "ordered"]
	},
	{
		label: "Task list",
		icon: ListTodo,
		format: (s) => list(s, "task"),
		aliases: ["todo", "checkbox"]
	}
];

export const QUOTE: Tool = {
	label: "Quote",
	icon: TextQuote,
	format: quote,
	aliases: ["blockquote"]
};

export const SELECTION_BLOCK_TOOLS: Tool[] = [...LIST_TOOLS, QUOTE];

export const SLASH_COMMANDS: Tool[] = [
	{ label: "Heading 1", icon: Heading1, format: (s) => heading(s, 1), aliases: ["h1", "title"] },
	{ label: "Heading 2", icon: Heading2, format: (s) => heading(s, 2), aliases: ["h2"] },
	{ label: "Heading 3", icon: Heading3, format: (s) => heading(s, 3), aliases: ["h3"] },
	...LIST_TOOLS,
	QUOTE,
	...BLOCK_TOOLS,
	{ ...IMAGE, aliases: ["picture", "photo"] }
];

export const matchCommands = (commands: Tool[], query: string): Tool[] => {
	const needle = query.toLowerCase();
	return commands.filter((command) =>
		[command.label, ...(command.aliases ?? [])].some((name) => {
			const words = name.toLowerCase().split(/\s+/);
			return words.join("").startsWith(needle) || words.some((w) => w.startsWith(needle));
		})
	);
};
