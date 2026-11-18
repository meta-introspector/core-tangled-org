import type { Component } from "svelte";
import type { SvelteHTMLElements } from "svelte/elements";
import Bold from "$icon/bold";
import Code from "$icon/code";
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
import {
	code,
	codeBlock,
	image,
	link,
	list,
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
}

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
	{ label: "Image", icon: Image, format: image, pick: true }
];

export const SELECTION_TOOLS = INLINE_TOOLS.filter((tool) => !tool.pick);

export const BLOCK_TOOLS: Tool[] = [
	{ label: "Code block", icon: SquareCode, format: codeBlock },
	{ label: "Table", icon: Table, format: table },
	{ label: "Separator", icon: SeparatorHorizontal, format: separator }
];

export const LIST_TOOLS: Tool[] = [
	{ label: "Bulleted list", icon: List, format: (s) => list(s, "bullet") },
	{ label: "Numbered list", icon: ListOrdered, format: (s) => list(s, "ordered") },
	{ label: "Task list", icon: ListTodo, format: (s) => list(s, "task") }
];
