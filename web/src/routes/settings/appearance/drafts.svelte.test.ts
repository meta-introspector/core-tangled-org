import { mount, unmount } from "svelte";
import { expect, it, onTestFinished, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import appCSS from "/src/app.css?inline";
import { readInstalledTheme, saveTheme } from "#lib/customThemeClient.ts";
import Appearance from "#routes/settings/appearance/+page@.svelte";
import { starters, template } from "#routes/settings/appearance/starters.ts";

vi.mock("$app/paths", async (original) => ({
	...(await original<object>()),
	resolve: (path: string) =>
		path.startsWith("/settings/appearance/preview/") ? "about:blank" : path
}));
vi.mock("#lib/auth.svelte.ts", () => ({ getAuth: () => null }));
vi.mock("$app/state", () => ({
	page: { url: new URL("https://tangled.test/settings/appearance") },
	navigating: {}
}));

function open() {
	const sheet = document.head.appendChild(document.createElement("style"));
	sheet.textContent = appCSS;
	const target = document.body.appendChild(document.createElement("div"));
	const component = mount(Appearance, { target });
	onTestFinished(async () => {
		await unmount(component);
		target.remove();
		sheet.remove();
		saveTheme(null);
		vi.unstubAllGlobals();
	});
}

const editor = page.getByRole("textbox", { name: "tangled-theme.css" });
const starter = page.getByRole("button", { name: "Starter themes" });
const apply = page.getByRole("button", { name: "Apply theme", exact: true });
const text = () =>
	Array.from(
		editor.element().querySelectorAll(":scope > [data-line]"),
		(line) => line.textContent
	).join("\n");

async function editDraft() {
	const original = text();
	await editor.click();
	await userEvent.keyboard("{End} ");
	await expect.poll(text).not.toBe(original);
	return text();
}

it("protects a draft when picking a starter or importing, and undoes either replacement", async () => {
	open();
	await expect.poll(() => text().trimEnd()).toBe(template.trimEnd());
	const draft = await editDraft();

	await starter.click();
	await page.getByRole("option", { name: "Fern" }).click();
	const confirm = page.getByRole("dialog", { name: "Replace your theme draft?" });
	await expect.element(confirm).toBeVisible();
	await confirm.getByRole("button", { name: "Cancel" }).click();
	await expect.poll(text).toBe(draft);
	await expect.element(starter).toHaveTextContent("Choose a starter");

	await starter.click();
	await page.getByRole("option", { name: "Fern" }).click();
	await confirm.getByRole("button", { name: "Load starter" }).click();
	await expect
		.poll(() => text().trimEnd())
		.toBe(starters.find(({ value }) => value === "fern")!.css.trimEnd());
	await page.getByRole("button", { name: "Undo", exact: true }).click();
	await expect.poll(text).toBe(draft);

	const imported = ":root { --color-background-default: plum; }";
	vi.stubGlobal(
		"fetch",
		vi.fn(async () => new Response(imported))
	);
	await page.getByRole("button", { name: "Load theme from a string", exact: true }).click();
	const load = page.getByRole("dialog", { name: "Load theme from a string" });
	await load.getByRole("textbox").fill("alice.test/example");
	await load.getByRole("button", { name: "Load theme", exact: true }).click();
	await expect.element(confirm).toBeVisible();
	await expect.poll(text).toBe(draft);
	await confirm.getByRole("button", { name: "Load theme" }).click();
	await expect.poll(text).toBe(imported);
	await page.getByRole("button", { name: "Undo", exact: true }).click();
	await expect.poll(text).toBe(draft);
});

it("can undo a reset of both the applied theme and the working draft", async () => {
	const installed = ":root { --color-background-default: plum; }";
	saveTheme(installed);
	open();
	await expect.poll(text).toBe(installed);
	const draft = await editDraft();

	await page.getByRole("button", { name: "More theme actions" }).click();
	await page.getByRole("menuitem", { name: "Reset custom CSS" }).click();
	const confirm = page.getByRole("dialog", { name: "Reset custom CSS?" });
	await expect.element(confirm).toBeVisible();
	expect(readInstalledTheme()?.css).toBe(installed);
	await confirm.getByRole("button", { name: "Reset custom CSS" }).click();
	await expect.poll(() => text().trimEnd()).toBe(template.trimEnd());
	expect(readInstalledTheme()).toBeNull();

	await page.getByRole("button", { name: "Undo", exact: true }).click();
	await expect.poll(text).toBe(draft);
	expect(readInstalledTheme()).toEqual({ css: installed, allowExternal: false });
});

it("reports the actual appearance of an edited single-mode theme on apply", async () => {
	open();
	await expect.poll(() => text().trimEnd()).toBe(template.trimEnd());
	const darkSite = document.documentElement.classList.contains("dark");
	const name = darkSite ? "Default Light" : "Default Dark";
	const mode = darkSite ? "light" : "dark";
	await starter.click();
	await page.getByRole("option", { name, exact: true }).click();
	await expect.poll(text).toContain(`/* ${name} */`);
	await editDraft();
	await apply.click();
	expect(document.documentElement.dataset.theme).toBe(mode);
	await expect
		.element(page.getByText(`Theme saved for ${mode} mode.`, { exact: false }))
		.toBeVisible();
});
