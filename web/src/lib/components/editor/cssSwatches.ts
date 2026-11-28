import { lexer, walk, type CssNode } from "@eslint/css-tree";
import { parseThemeCSS } from "#lib/components/editor/parseThemeCSS.ts";

export interface ColorToken {
	offset: number;
	source: string;
	hex: string;
}

export interface ColorSource {
	offset: number;
	source: string;
	selector?: string;
}

// css-tree declares a CssNode here but returns a grammar match tree
interface Match {
	syntax: { type: string; name?: string } | null;
	match?: Match[];
	node?: CssNode;
}

type AddColor = (node: CssNode) => void;

function matchedColors(match: Match, add: AddColor) {
	if (match.syntax?.type === "Type") {
		if (match.syntax.name === "color") {
			while (match.match?.length) match = match.match[0];
			if (match.node) add(match.node);
			return;
		}
		if (match.syntax.name === "image" && match.match?.[0].syntax?.name !== "gradient") return;
	}
	for (const child of match.match ?? []) matchedColors(child, add);
}

const channels = lexer.getType("color-function")?.syntax;

function colorProbe(node: CssNode): CssNode {
	return { type: "Hash", value: "000", loc: node.loc };
}

function probeValue(node: CssNode, css: string): CssNode | undefined {
	if (
		node.type !== "Value" &&
		node.type !== "Function" &&
		node.type !== "Parentheses" &&
		node.type !== "Brackets"
	)
		return node;
	if (node.type === "Function") {
		const end = node.loc!.end.offset;
		if (css[end - 1] !== ")" || node.children.last?.loc?.end.offset === end) return;
	}
	let changes: Map<CssNode, CssNode> | undefined;
	for (const child of node.children) {
		const probe = probeValue(child, css);
		if (!probe) return;
		if (child !== probe) (changes ??= new Map()).set(child, probe);
	}
	if (node.type === "Function") {
		const name = node.name.toLowerCase();
		if (name === "var") {
			const ident = node.children.first;
			if (
				ident?.type !== "Identifier" ||
				!ident.name.startsWith("--") ||
				ident.name.length === 2
			)
				return;
			return colorProbe(node);
		}
		if (
			changes &&
			channels?.type === "Group" &&
			channels.terms.some((term) => term.type === "Type" && term.name === name + "()")
		)
			return colorProbe(node);
	}
	return changes
		? { ...node, children: node.children.map((child) => changes.get(child) ?? child) }
		: node;
}

function customColors(node: CssNode, add: AddColor) {
	if (node.type === "Hash" || node.type === "Identifier" || node.type === "Function") {
		if (lexer.matchType("color", node).matched) add(node);
		else if (node.type === "Function") {
			const match =
				lexer.matchType("gradient", node).matched ??
				lexer.matchType("filter-function", node).matched;
			if (match) matchedColors(match as unknown as Match, add);
		}
	}
}

export function colorSources(css: string, ast = parseThemeCSS(css)): ColorSource[] {
	const colors: ColorSource[] = [];
	if (!ast) return colors;
	walk(ast, {
		visit: "Declaration",
		enter(declaration) {
			if (declaration.type !== "Declaration") return;
			const property = declaration.property.toLowerCase();
			const custom = property.startsWith("--");
			if (!custom && !lexer.getProperty(property)) return;
			const value = probeValue(declaration.value, css);
			if (value?.type !== "Value") return;
			const prelude = this.rule?.prelude.loc;
			const selector = prelude
				? css.slice(prelude.start.offset, prelude.end.offset)
				: undefined;
			function add(node: CssNode) {
				if (!node.loc) return;
				const offset = node.loc.start.offset;
				const source = css.slice(offset, node.loc.end.offset);
				if (!source.includes("\\")) colors.push({ offset, source, selector });
			}
			if (custom) value.children.forEach((node) => customColors(node, add));
			else {
				const match = lexer.matchProperty(property, value).matched;
				if (match) matchedColors(match as unknown as Match, add);
			}
		}
	});
	return colors;
}

export function swatchHex(source: string): string | undefined {
	if (!source.startsWith("#") || !lexer.matchType("hex-color", source).matched) return;
	return source.length === 5 ? "#" + [...source.slice(1)].map((c) => c + c).join("") : source;
}

export function cssSwatches(css: string): ColorToken[] {
	return literalSwatches(colorSources(css));
}

export function literalSwatches(sources: ColorSource[]): ColorToken[] {
	return sources.flatMap(({ offset, source }) => {
		const hex = swatchHex(source);
		return hex ? [{ offset, source, hex }] : [];
	});
}
