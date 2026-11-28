import { describe, expect, it } from "vitest";
import { checkThemeClasses } from "./theme-classes.ts";

const owner = "lib/Card.svelte";
const hook = { name: "tngl-card", owners: [owner] };
const check = (source: string) => checkThemeClasses([hook], [[owner, source]]);

describe("public theme hooks", () => {
	it.each([
		'<section class="grid tngl-card" />',
		'<Card class={[active && "tngl-card", other]} />',
		"<section class:tngl-card={active} />"
	])("reads a class on an element or component", (source) => expect(check(source)).toEqual([]));

	it("recognizes static classes in the variant builder used by the markup", () => {
		const source = `<script module>export const card = tv({
			base: ["grid tngl-card"], slots: {root: "tngl-body"},
			variants: {kind: {reply: {root: "tngl-reply"}}}
		});</script>
		<script>const styles = $derived(card({kind}));</script>
		<section class={styles.root()} />`;
		const hooks = [hook, { ...hook, name: "tngl-body" }, { ...hook, name: "tngl-reply" }];
		expect(checkThemeClasses(hooks, [[owner, source]])).toEqual([]);
	});

	it("accepts an exported TS variant builder, not a plain exported string", () => {
		const field = "lib/inputField.ts";
		const source = `import { tv } from "tailwind-variants";
			export const inputField = tv({base: "tngl-input"});
			export const example = "tngl-example";`;
		const hooks = ["tngl-input", "tngl-example"].map((name) => ({ name, owners: [field] }));
		expect(checkThemeClasses(hooks, [[field, source]])).toEqual([
			`${field}: does not emit tngl-example`
		]);
	});

	it("does not count references as emitted classes", () => {
		const source = `<script>
			const card = tv({base: "tngl-card"});
			const example = "tngl-card";
		</script>
		<!-- <section class="tngl-card" /> -->
		<section data-example="tngl-card" class={active === "tngl-card" ? "on" : "off"}>
			<span class="[&_.tngl-card]:hidden">{example}</span>
		</section>
		<style>.tngl-card { color: red }</style>`;
		expect(check(source)).toEqual([`${owner}: does not emit tngl-card`]);
	});

	it.each([
		"<div class={`tngl-${kind}`} />",
		'<div class={"tngl-" + kind} />',
		'<div class="tngl-{kind}" />'
	])("rejects constructed public class names", (source) => {
		expect(checkThemeClasses([], [[owner, source]])).toEqual([
			`${owner}: use a literal public theme hook, not a constructed class name`
		]);
	});

	it("reports missing and unlisted owners without counting fixtures", () => {
		const files = ["lib/Moved.svelte", "lib/Card.stories.svelte", "fixtures/Card.svelte"];
		const errors = checkThemeClasses(
			[hook],
			files.map((file) => [file, '<article class="tngl-card" />'])
		);
		expect(errors).toEqual([
			"lib/Moved.svelte: not a listed owner of tngl-card",
			`${owner}: does not emit tngl-card`
		]);
	});

	it("reports undocumented references, but not the manifest or x-tngl record fields", () => {
		expect(
			checkThemeClasses(
				[],
				[
					["lib/themeHooks.ts", '"tngl-deleted"'],
					["app.css", "/* .tngl-* */ .tngl-missing:hover {}"],
					["fixtures/demo.ts", '".tngl-missing"'],
					["lib/fields.ts", '"x-tngl-editor"']
				]
			)
		).toEqual([
			"app.css: undocumented theme hook tngl-missing",
			"fixtures/demo.ts: undocumented theme hook tngl-missing"
		]);
	});
});
