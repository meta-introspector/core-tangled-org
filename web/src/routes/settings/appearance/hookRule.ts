import type { RuleTarget } from "#routes/settings/appearance/inspectTarget.ts";
import { find, generate, walk } from "@eslint/css-tree";
import { parseThemeCSS } from "#lib/components/editor/parseThemeCSS.ts";
import { themeHooks } from "#lib/themeHooks.ts";

const names: ReadonlySet<string> = new Set(themeHooks.map(({ name }) => name));
type Rule = { start: number; end: number; selector: string; branches: Map<string, number> };

export function themeRules(css: string, sheet = parseThemeCSS(css)) {
	const rules: Rule[] = [];
	if (!sheet) return rules;
	walk(sheet, {
		enter(rule) {
			if (rule.type !== "Rule") return;
			const { prelude, loc } = rule;
			if (!loc || prelude.type !== "SelectorList" || !rule.block.loc) return;
			if (!find(prelude, (node) => node.type === "ClassSelector" && names.has(node.name)))
				return;
			const branches = new Map<string, number>();
			if (!this.atrule && !this.rule) {
				for (const branch of prelude.children) {
					if (branch.loc) branches.set(generate(branch), branch.loc.start.offset);
				}
			}
			const end = loc.end.offset;
			rules.push({
				start: loc.start.offset,
				end: css[end - 1] === "}" ? end - 1 : end,
				selector: css.slice(loc.start.offset, rule.block.loc.start.offset).trimEnd(),
				branches
			});
		}
	});
	return rules;
}

export function selectorAt(rules: Rule[], offset: number | undefined) {
	if (offset !== undefined)
		return rules.findLast(({ start, end }) => start <= offset && offset <= end)?.selector;
}

function editableValue(property: string, value: string) {
	if (!value || /[{};]/.test(value)) return "inherit";
	// browsers report an infinite pill radius as a huge pixel value
	if (property === "border-radius" && value.endsWith("px") && Number(value.slice(0, -2)) > 9999)
		return "9999px";
	const rgb = /^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/.exec(value);
	if (!rgb) return value;
	const bytes = rgb.slice(1, 4).map(Number);
	if (rgb[4]) bytes.push(Math.round(Number(rgb[4]) * 255));
	return "#" + bytes.map((n) => n.toString(16).padStart(2, "0")).join("");
}

export function hookRule(
	css: string,
	rules: Rule[],
	{ selector: shared, properties }: RuleTarget,
	mode: "light" | "dark",
	style: Pick<CSSStyleDeclaration, "getPropertyValue">
) {
	const scoped = `${mode === "dark" ? ".dark" : ":root:not(.dark)"} ${shared}`;
	for (const selector of [scoped, shared]) {
		for (const rule of rules) {
			const offset = rule.branches.get(selector);
			if (offset !== undefined) return { offset, append: "" };
		}
	}
	const eol = css.match(/\r\n|\n|\r/)?.[0] ?? "\n";
	const gap = !css || css.endsWith(eol + eol) ? "" : css.endsWith(eol) ? eol : eol + eol;
	const body = properties
		.map((property) => {
			const value = style.getPropertyValue(property).trim();
			return `\t${property}: ${editableValue(property, value)};`;
		})
		.join(eol);
	const head = `${gap}${scoped} {${eol}`;
	return { offset: css.length + head.length + 1, append: `${head}${body}${eol}}${eol}` };
}
