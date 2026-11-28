import { lexer, tokenize, tokenTypes } from "@eslint/css-tree";
import {
	swatchHex,
	type ColorSource,
	type ColorToken
} from "#lib/components/editor/cssSwatches.ts";

function literal(source: string) {
	if (!source.includes("(")) {
		return (
			source.toLowerCase() === "transparent" ||
			!!lexer.matchType("named-color", source).matched
		);
	}
	return (
		source.indexOf("(") === source.lastIndexOf("(") &&
		!source.toLowerCase().includes("from") &&
		!source.includes("--") &&
		!!lexer.matchType("color-function", source).matched
	);
}

function targetStyles(doc: Document, selector?: string) {
	try {
		const target = selector ? doc.querySelector(selector) : doc.documentElement;
		if (target && doc.defaultView) {
			return {
				style: doc.defaultView.getComputedStyle(target),
				typed: target.computedStyleMap?.()
			};
		}
	} catch {
		// a selector in the draft may be incomplete
	}
}

function colorProbe(doc: Document, source: string, target: ReturnType<typeof targetStyles>) {
	if ((!target && !literal(source)) || source.includes("\\")) return;
	const probe = doc.createElement("span");
	// an invalid shadow computes to none, distinct from transparent black
	probe.style.boxShadow = `0 0 rgb(from ${source} r g b / alpha)`;
	if (!probe.style.boxShadow) return;
	if (target) {
		const { style, typed } = target;
		probe.style.color = style.color;
		probe.style.colorScheme = style.colorScheme;
		tokenize(source, (type, start, end) => {
			if (type !== tokenTypes.Ident || !source.startsWith("--", start)) return;
			const name = source.slice(start, end);
			const value = style.getPropertyValue(name) || (typed?.has(name) ? " " : "initial");
			probe.style.setProperty(name, value);
		});
	}
	return probe;
}

function toHex(shadow: string) {
	const values = /color\(srgb ([^()]+)\)/.exec(shadow)?.[1];
	if (!values) return;
	const channels = values.split(/\s+(?:\/\s+)?/).map(Number);
	if (!channels.every(Number.isFinite)) return;
	return (
		"#" +
		channels
			.map((n) => {
				const byte = Math.round(255 * Math.max(0, Math.min(1, n)));
				return byte.toString(16).padStart(2, "0");
			})
			.join("")
	);
}

export function resolveColors(doc: Document, sources: ColorSource[]): ColorToken[] {
	const groups = new Map<string | undefined, Map<string, ColorToken[]>>();
	const tokens = sources.map(({ offset, source, selector }) => {
		const token = { offset, source, hex: swatchHex(source) ?? "" };
		if (token.hex) return token;
		let group = groups.get(selector);
		if (!group) {
			group = new Map();
			groups.set(selector, group);
		}
		const matches = group.get(source);
		if (matches) matches.push(token);
		else group.set(source, [token]);
		return token;
	});
	if (!groups.size) return tokens;

	const host = doc.createElement("span");
	host.style.setProperty("display", "none", "important");
	const shadow = host.attachShadow({ mode: "closed" });
	const probes = new Map<HTMLElement, ColorToken[]>();
	for (const [selector, group] of groups) {
		const target = targetStyles(doc, selector);
		for (const [source, matches] of group) {
			const probe = colorProbe(doc, source, target);
			if (!probe) continue;
			shadow.append(probe);
			probes.set(probe, matches);
		}
	}
	if (probes.size && doc.defaultView) {
		doc.documentElement.append(host);
		try {
			for (const [probe, matches] of probes) {
				const hex = toHex(doc.defaultView.getComputedStyle(probe).boxShadow);
				if (hex) for (const token of matches) token.hex = hex;
			}
		} finally {
			host.remove();
		}
	}
	return tokens.filter((token) => token.hex);
}
