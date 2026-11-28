import { themeHooks } from "#lib/themeHooks.ts";

export type RuleTarget = { selector: string; properties: readonly string[] };
const generic = ["tngl-comment", "tngl-input", "tngl-button", "tngl-link", "tngl-card"];
const hooks = [...themeHooks].sort((a, b) => generic.indexOf(a.name) - generic.indexOf(b.name));
const components = hooks.map(({ name }) => `.${name}`).join(",");
const parts =
	"a,button,input,textarea,select,summary,h1,h2,h3,h4,h5,h6,p,code,pre,strong,em,time,li,th,td,blockquote";
export const inspectable = `${components},${parts}`;

export function inspectTarget(node: Element | null) {
	const owner = node?.closest?.(components);
	const hook = owner && hooks.find(({ name }) => owner.classList.contains(name));
	if (!owner || !hook) return;
	let selector = `.${hook.name}`;
	if (hook.name === "tngl-badge") {
		for (const attr of ["data-color", "data-state"]) {
			const value = owner.getAttribute(attr);
			if (value) {
				selector += `[${attr}=${CSS.escape(value)}]`;
				break;
			}
		}
	}
	const part = node?.closest(parts);
	if (
		part &&
		part !== owner &&
		owner.contains(part) &&
		!owner.matches("a,button,select,[role=option],[role=menuitem]")
	) {
		return { element: part, selector: `${selector} ${part.localName}`, properties: ["color"] };
	}
	return { element: owner, selector, properties: hook.properties };
}

const paintRole =
	/^(bg|text|border|ring|inset-ring|outline|fill|stroke)-((?:foreground|background|border|shadow|alpha)-[\w-]+)(?:\/\d+)?$/;
const radiusRole = /^rounded-(xs|sm|md|lg|xl|[2-4]xl)$/;
const assignedColor = /^\[--[\w-]+:var\((--color-[\w-]+)\)\]$/;

export function ruleTarget(
	target: RuleTarget & { element: Element },
	style: CSSStyleDeclaration
): RuleTarget {
	const { element, selector } = target;
	const properties = new Set<string>();
	let hasTextRole = false;
	let radius: string | undefined;
	const mode = element.ownerDocument.documentElement.classList.contains("dark")
		? "dark"
		: "light";
	const overrides = new Set<string>();
	for (const name of element.classList) {
		if (!name.startsWith(`${mode}:`)) continue;
		const paint = paintRole.exec(name.slice(mode.length + 1));
		if (paint) overrides.add(paint[1]);
	}
	for (const name of element.classList) {
		const utility = name.startsWith(`${mode}:`) ? name.slice(mode.length + 1) : name;
		const corner = radiusRole.exec(utility)?.[1];
		if (corner) radius = `--radius-${corner}`;
		if (utility === "rounded-full") radius = "border-radius";
		const paint = paintRole.exec(utility);
		if (paint && utility === name && overrides.has(paint[1])) continue;
		const token = paint ? `--color-${paint[2]}` : assignedColor.exec(utility)?.[1];
		if (token && style.getPropertyValue(token).trim()) {
			properties.add(token);
			if (utility.startsWith("text-")) hasTextRole = true;
		}
	}
	for (const prop of target.properties) {
		if (prop !== "color" || !hasTextRole) properties.add(prop);
	}
	if (radius && style.getPropertyValue(radius).trim()) properties.add(radius);
	return { selector, properties: [...properties] };
}
