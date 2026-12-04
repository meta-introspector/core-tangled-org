import { expect, it, onTestFinished } from "vitest";
import { mount, unmount } from "svelte";
import appCSS from "/src/app.css?inline";
import Tag from "#lib/components/ui/Tag.svelte";
import TicketStatePill from "#lib/components/repo/tickets/TicketStatePill.svelte";
import { inspectTarget, ruleTarget } from "#routes/settings/appearance/inspectTarget.ts";
import { hookRule, themeRules } from "#routes/settings/appearance/hookRule.ts";

function preview() {
	const frame = document.body.appendChild(document.createElement("iframe"));
	const doc = frame.contentDocument!;
	doc.documentElement.className = "dark";
	doc.documentElement.dataset.theme = "dark";
	const sheet = doc.createElement("style");
	sheet.textContent = appCSS;
	doc.head.append(sheet);
	onTestFinished(() => frame.remove());
	function starter(el: Element, css = "", mode: "dark" | "light" = "dark") {
		const style = getComputedStyle(el);
		return hookRule(css, themeRules(css), ruleTarget(inspectTarget(el)!, style), mode, style)
			.append;
	}
	return { doc, starter };
}

it("offers the clicked badge’s fill and foreground without changing its appearance", async () => {
	const { doc, starter } = preview();
	const pill = mount(TicketStatePill, { target: doc.body });
	onTestFinished(() => unmount(pill));
	const open = doc.querySelector(".tngl-badge")!;
	const openRule = starter(open);
	expect(openRule).toContain(".dark .tngl-badge[data-state=open] {");
	expect(openRule).toContain("--color-background-success-emphasis:");
	expect(openRule).toContain("--color-foreground-on-success-emphasis:");
	expect(openRule).toContain("--radius-md:");
	const colors = () => [getComputedStyle(open).color, getComputedStyle(open).backgroundColor];
	const before = colors();
	const custom = doc.createElement("style");
	custom.textContent = openRule;
	doc.head.append(custom);
	expect(colors()).toEqual(before);
	custom.textContent = openRule.replace(
		/(--color-foreground-on-success-emphasis:) [^;]+/,
		"$1 #123456"
	);
	expect(colors()).toEqual(["rgb(18, 52, 86)", before[1]]);
});

it("opens a muted tag’s own rule even with existing ticket colors on the shared hook", async () => {
	const { doc, starter } = preview();
	const pill = mount(TicketStatePill, { target: doc.body });
	const tag = mount(Tag, { target: doc.body, props: { color: "muted" } });
	onTestFinished(async () => {
		await unmount(tag);
		await unmount(pill);
	});
	const [open, muted] = doc.querySelectorAll(".tngl-badge");
	const custom = doc.createElement("style");
	doc.head.append(custom);
	const colors = () => [getComputedStyle(open).color, getComputedStyle(open).backgroundColor];
	const shared =
		".dark .tngl-badge { --color-background-success-emphasis: #1eaa8a; --radius-md: 0.2rem; }";
	custom.textContent = shared;
	const topic = starter(muted, shared);
	expect(topic).toContain(".dark .tngl-badge[data-color=muted] {");
	expect(topic).toContain("border-radius: 9999px;");
	custom.textContent = shared + ".tngl-badge { border-radius: 6px 2px; }";
	expect(starter(muted, shared)).toContain("border-radius: 6px 2px;");
	custom.textContent = shared;
	for (const prop of ["--color-background-inset", "--color-foreground-default"])
		expect(topic).toContain(`${prop}:`);
	for (const prop of [
		"--color-alpha-dark-5",
		"--color-foreground-on-success-emphasis",
		"--radius-md"
	])
		expect(topic).not.toContain(`${prop}:`);
	const originalPill = colors();
	custom.textContent =
		shared +
		topic
			.replace(/(--color-background-inset:) [^;]+/, "$1 #abcdef")
			.replace(/(--color-foreground-default:) [^;]+/, "$1 #112233")
			.replace(/(border-radius:) [^;]+/, "$1 2px");
	const paint = getComputedStyle(muted);
	expect([paint.backgroundColor, paint.color, paint.borderTopLeftRadius]).toEqual([
		"rgb(171, 205, 239)",
		"rgb(17, 34, 51)",
		"2px"
	]);
	expect(colors()).toEqual(originalPill);
	expect(starter(muted, custom.textContent)).toBe("");
	doc.documentElement.classList.remove("dark");
	doc.documentElement.dataset.theme = "light";
	const light = starter(muted, "", "light");
	expect(light).toContain("--color-alpha-dark-5");
	expect(light).not.toContain("--color-background-inset");
});
