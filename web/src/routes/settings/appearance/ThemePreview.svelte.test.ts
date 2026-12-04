import { expect, it, onTestFinished } from "vitest";
import { fromStore, writable } from "svelte/store";
import { mount, tick, unmount } from "svelte";
import ThemePreview from "#routes/settings/appearance/ThemePreview.svelte";
import type { PreviewPage } from "#routes/settings/appearance/previewPages.ts";

it("keeps the themed preview visible until the next page is styled", async () => {
	const target = document.body.appendChild(document.createElement("div"));
	const selection = writable<PreviewPage>("issue");
	const current = fromStore(selection);
	const preview = mount(ThemePreview, {
		target,
		props: {
			css: ".dark body { background-color: #302923; }",
			mode: "dark",
			get view() {
				return current.current;
			},
			onnavigate: () => {},
			inspect: false,
			oninspect: () => {}
		}
	});
	onTestFinished(async () => {
		await unmount(preview);
		target.remove();
	});
	const first = target.querySelector("iframe")!;
	const fixture = (view: PreviewPage) =>
		`<main data-preview-page="${view}" data-preview-external="false"></main>`;
	first.srcdoc = fixture("issue");
	await expect.poll(() => first.inert).toBe(false);

	selection.set("dashboard");
	await tick();
	const next = target.querySelector<HTMLIFrameElement>('iframe[title="Loading theme preview"]')!;
	expect(first.isConnected).toBe(true);
	expect(first.classList.contains("invisible")).toBe(false);
	expect(next.classList.contains("invisible")).toBe(true);
	expect(first.inert).toBe(true);
	next.srcdoc = fixture("dashboard");

	await expect.poll(() => next.inert).toBe(false);
	expect(first.isConnected).toBe(false);
	expect(next.inert).toBe(false);
	expect(next.contentDocument?.documentElement.classList.contains("dark")).toBe(true);
	expect(getComputedStyle(next.contentDocument!.body).backgroundColor).toBe("rgb(48, 41, 35)");
});

it("outlines every cursor match, but inspects the nearest specific hook", async () => {
	const target = document.body.appendChild(document.createElement("div"));
	let chosen: string | undefined;
	let sampled: string | undefined;
	const selection = writable<string | undefined>('.tngl-button[data-variant="primary"]');
	const active = fromStore(selection);
	const preview = mount(ThemePreview, {
		target,
		props: {
			css: ".tngl-comment-reply { --color-foreground-muted: #aabbcc; }",
			mode: "light",
			view: "issue",
			onnavigate: () => {},
			inspect: true,
			get activeSelector() {
				return active.current;
			},
			oninspect: (target, style) => {
				chosen = target.selector;
				sampled = style.getPropertyValue("--color-foreground-muted").trim();
			}
		}
	});
	onTestFinished(async () => {
		await unmount(preview);
		target.remove();
	});
	const frame = target.querySelector("iframe")!;
	frame.srcdoc = `<main data-preview-page="issue" data-preview-external="false"><nav class="tngl-topbar"></nav>
		<button class="tngl-button">Close</button>
		<section class="tngl-comment"><p>Top comment</p><a class="tngl-user"><span class="tngl-user-handle">fern</span></a></section>
		<section class="tngl-comment tngl-comment-reply"><span>Reply</span></section>
		<button class="tngl-button" data-variant="primary">Submit</button>
		<button class="tngl-menu-trigger tngl-button" aria-haspopup="menu" aria-controls="options">Options</button>
		<button command="show-modal" commandfor="example">Approve CI</button><dialog id="example" class="tngl-modal">Hello</dialog>
		<div id="options" class="tngl-menu" popover="manual"><button class="tngl-menu-item tngl-button" role="menuitem">Item</button></div></main>`;
	await expect
		.poll(() => frame.contentDocument?.querySelector("[data-preview-page]"))
		.toBeTruthy();
	const doc = frame.contentDocument!;

	frame.style.height = "100px";
	const header = doc.querySelector("nav")!;
	header.style.height = "200px";
	selection.set(undefined);
	await expect.poll(() => doc.querySelector("[data-theme-inspected]")).toBeNull();
	selection.set('.tngl-button[data-variant="primary"]');
	const primary = doc.querySelector('.tngl-button[data-variant="primary"]')!;
	const secondary = doc.querySelector('.tngl-button:not([data-variant="primary"])')!;
	await expect.poll(() => primary.hasAttribute("data-theme-inspected")).toBe(true);
	expect(secondary.hasAttribute("data-theme-inspected")).toBe(false);
	expect(primary.getBoundingClientRect().top).toBeLessThan(doc.documentElement.clientHeight);
	selection.set(".tngl-button");
	await expect.poll(() => secondary.hasAttribute("data-theme-inspected")).toBe(true);
	expect(getComputedStyle(primary).outlineStyle).toBe("solid");
	selection.set(undefined);
	await expect.poll(() => doc.querySelector("[data-theme-inspected]")).toBeNull();
	const reply = doc.querySelector(".tngl-comment-reply span")!;
	reply.dispatchEvent(new Event("pointerover", { bubbles: true }));
	await expect.poll(() => target.textContent).toContain(".tngl-comment-reply");
	expect(getComputedStyle(reply.closest(".tngl-comment-reply")!).outlineStyle).toBe("solid");
	const click = new MouseEvent("click", { bubbles: true, cancelable: true });
	reply.dispatchEvent(click);
	expect(click.defaultPrevented).toBe(true);
	expect(chosen).toBe(".tngl-comment-reply");
	expect(sampled).toBe("#aabbcc");
	(doc.querySelector(".tngl-user-handle") as HTMLElement).click();
	expect(chosen).toBe(".tngl-user-handle");
	(doc.querySelector(".tngl-comment p") as HTMLElement).click();
	expect(chosen).toBe(".tngl-comment p");
	const parent = doc.querySelector<HTMLElement>(".tngl-comment:not(.tngl-comment-reply)")!;
	expect(parent.tabIndex).toBe(0);
	parent.focus();
	parent.dispatchEvent(
		new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })
	);
	expect(chosen).toBe(".tngl-comment");
	const trigger = doc.querySelector<HTMLButtonElement>(".tngl-menu-trigger")!;
	trigger.click();
	expect(doc.querySelector(":popover-open")).toBe(doc.getElementById("options"));
	expect(chosen).toBe(".tngl-menu-trigger");
	doc.querySelector<HTMLButtonElement>(".tngl-menu-item")!.click();
	expect(chosen).toBe(".tngl-menu-item");
	expect(doc.querySelector(":popover-open")).toBe(doc.getElementById("options"));
	window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
	expect(trigger.getAttribute("aria-expanded")).toBe("false");
	expect(doc.querySelector(":popover-open")).toBeNull();
	doc.querySelector<HTMLButtonElement>('[commandfor="example"]')!.click();
	const dialog = doc.querySelector("dialog")!;
	expect(dialog.matches(":modal")).toBe(true);
	dialog.click();
	expect(chosen).toBe(".tngl-modal");
	window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
	expect(dialog.open).toBe(false);
});

it("only styles the fixture loaded for the current view and permission", async () => {
	const target = document.body.appendChild(document.createElement("div"));
	const draft = writable({ css: ":root { --draft: first; }", allowExternal: false });
	const current = fromStore(draft);
	let destination: string | undefined;
	const preview = mount(ThemePreview, {
		target,
		props: {
			get css() {
				return current.current.css;
			},
			get allowExternal() {
				return current.current.allowExternal;
			},
			mode: "light",
			view: "issue",
			inspect: false,
			onnavigate: (view) => (destination = view),
			oninspect: () => {}
		}
	});
	onTestFinished(async () => {
		await unmount(preview);
		target.remove();
	});
	const iframe = () => target.querySelector("iframe")!;
	async function fixture(view: string, external: boolean) {
		const frame = iframe();
		frame.srcdoc = `<main data-preview-page="${view}" data-preview-external="${external}"><a href="/garden.example">Garden</a></main>`;
		await expect
			.poll(() =>
				frame.contentDocument?.querySelector(
					`[data-preview-page="${view}"][data-preview-external="${external}"]`
				)
			)
			.toBeTruthy();
		await tick();
		return frame.contentDocument!;
	}

	const first = iframe();
	expect(new URL(first.src).search).toBe("");
	let doc = await fixture("issue", false);
	await expect.poll(() => doc.head.textContent).toContain("--draft: first");
	draft.set({ css: ":root { --draft: second; }", allowExternal: true });
	await tick();
	expect(iframe()).not.toBe(first);
	expect(new URL(iframe().src).searchParams.get("external")).toBe("1");
	expect(doc.head.textContent).not.toContain("--draft: second");
	const second = iframe();
	doc = await fixture("issue", true);
	await expect.poll(() => doc.head.textContent).toContain("--draft: second");
	doc.querySelector("a")!.click();
	expect(destination).toBe("profile");
	draft.set({ css: ":root { --draft: replacement; }", allowExternal: false });
	await tick();
	expect(iframe()).not.toBe(second);
	expect(new URL(iframe().src).search).toBe("");
	expect(doc.head.textContent).not.toContain("--draft: replacement");
	for (const [view, external] of [
		["issue", true],
		["profile", false]
	] as const) {
		doc = await fixture(view, external);
		await expect.poll(() => target.textContent).toContain("Could not load the preview.");
		expect(doc.head.querySelector("style")).toBeNull();
	}
	doc = await fixture("issue", false);
	await expect.poll(() => doc.head.textContent).toContain("--draft: replacement");
});
