import { parse, type AST } from "svelte/compiler";

type Hook = { name: string; owners: readonly string[] };
const tvFields = new Set(["base", "slots", "variants"]);
const hookName = /(?<![\w-])tngl-[\w-]+/g;
const nonProduction =
	/(?:^|\/)(?:fixtures|__fixtures__|__tests__)\/|(?:Fixture|\.stories|\.test|\.spec)\.(?:svelte|ts)$/;

type Expression = AST.ExpressionTag["expression"];

const callName = (node: Expression) =>
	node.type === "CallExpression" && node.callee.type === "Identifier" ? node.callee.name : null;

function emittedHooks(file: string, source: string, errors: string[]) {
	const module = file.endsWith(".ts");
	const ast = parse(module ? `<script module lang="ts">${source}</script>` : source, {
		modern: true,
		filename: file
	});
	const found = new Set<string>();
	const bindings = new Map<string, Expression>();
	for (const script of [ast.module, ast.instance]) {
		for (const statement of script?.content.body ?? []) {
			const exported = statement.type === "ExportNamedDeclaration";
			const decl = exported ? statement.declaration : statement;
			if (decl?.type !== "VariableDeclaration" || decl.kind !== "const") continue;
			for (const { id, init } of decl.declarations) {
				if (id.type !== "Identifier" || !init) continue;
				bindings.set(id.name, init);
				if (module && exported && callName(init) === "tv") expression(init);
			}
		}
	}
	function add(text: string) {
		for (const token of text.split(/\s+/)) {
			if (!token.startsWith("tngl-")) continue;
			if (token.includes("\0"))
				errors.push(
					`${file}: use a literal public theme hook, not a constructed class name`
				);
			else found.add(token);
		}
	}
	function tvClasses(node: Expression, config = false) {
		if (node.type !== "ObjectExpression") return expression(node);
		for (const prop of node.properties) {
			if (prop.type !== "Property") continue;
			if (config && (prop.key.type !== "Identifier" || !tvFields.has(prop.key.name)))
				continue;
			tvClasses(prop.value as Expression);
		}
	}
	function expression(node: Expression) {
		switch (node.type) {
			case "Identifier": {
				const init = bindings.get(node.name);
				if (init) {
					bindings.delete(node.name);
					expression(init);
				}
				break;
			}
			case "MemberExpression":
				if (node.object.type !== "Super") expression(node.object);
				break;
			case "CallExpression": {
				const [arg] = node.arguments;
				if (callName(node) === "tv" && arg?.type === "ObjectExpression") {
					tvClasses(arg, true);
				} else if (callName(node) === "$derived" && arg && arg.type !== "SpreadElement") {
					expression(arg);
				} else if (node.callee.type !== "Super") expression(node.callee);
				break;
			}
			case "TemplateLiteral":
				add(node.quasis.map((part) => part.value.raw).join("\0"));
				break;
			case "BinaryExpression":
				if (
					node.operator === "+" &&
					node.left.type === "Literal" &&
					typeof node.left.value === "string"
				)
					add(node.left.value + "\0");
				break;
			case "Literal":
				if (typeof node.value === "string") add(node.value);
				break;
			case "ArrayExpression":
				for (const item of node.elements)
					if (item && item.type !== "SpreadElement") expression(item);
				break;
			case "LogicalExpression":
				if (node.operator !== "&&") expression(node.left);
				expression(node.right);
				break;
			case "ConditionalExpression":
				expression(node.consequent);
				expression(node.alternate);
		}
	}
	function visit(value: unknown): void {
		if (!value || typeof value !== "object") return;
		const node = value as AST.AttributeLike;
		if (node.type === "ClassDirective") add(node.name);
		if (node.type === "Attribute" && node.name === "class" && node.value !== true) {
			const parts = Array.isArray(node.value) ? node.value : [node.value];
			for (const part of parts)
				if (part.type === "ExpressionTag") expression(part.expression);
			add(parts.map((part) => (part.type === "Text" ? part.data : "\0")).join(""));
		}
		for (const [key, child] of Object.entries(value)) {
			if (key !== "metadata" && key !== "expression") visit(child);
		}
	}
	visit(ast.fragment);
	return found;
}

export function checkThemeClasses(hooks: readonly Hook[], sources: Iterable<[string, string]>) {
	const manifest = new Map(hooks.map((hook) => [hook.name, hook.owners]));
	const emitted = new Map<string, Set<string>>();
	const errors: string[] = [];
	for (const [file, source] of sources) {
		if (file === "lib/themeHooks.ts" || !source.includes("tngl-")) continue;
		for (const name of new Set(source.match(hookName))) {
			if (!manifest.has(name)) errors.push(`${file}: undocumented theme hook ${name}`);
		}
		const module = file.endsWith(".ts") && source.includes("tailwind-variants");
		if (nonProduction.test(file) || !(module || file.endsWith(".svelte"))) continue;
		const names = emittedHooks(file, source, errors);
		emitted.set(file, names);
		for (const name of names) {
			const owners = manifest.get(name);
			if (owners && !owners.includes(file))
				errors.push(`${file}: not a listed owner of ${name}`);
		}
	}
	for (const { name, owners } of hooks) {
		if (!owners.length) errors.push(`${name}: no listed owners`);
		for (const file of owners) {
			if (!emitted.get(file)?.has(name)) errors.push(`${file}: does not emit ${name}`);
		}
	}
	return errors;
}
