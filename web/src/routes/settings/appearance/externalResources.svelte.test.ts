import { mount, unmount } from "svelte";
import { expect, it, onTestFinished, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import Appearance from "#routes/settings/appearance/+page@.svelte";

vi.mock("$app/paths", async (original) => ({
	...(await original<object>()),
	resolve: (path: string) =>
		path.startsWith("/settings/appearance/preview/") ? "about:blank" : path
}));
vi.mock("#lib/auth.svelte.ts", () => ({ getAuth: () => null }));
vi.mock("$app/state", () => ({
	page: { url: new URL("https://tangled.test/settings/appearance?string=alice.test/demo") },
	navigating: {}
}));

it("keeps consent through edits but not a new string", async () => {
	const css = '@import "https://127.0.0.1:1/paper.css";';
	let incoming = css;
	vi.stubGlobal(
		"fetch",
		vi.fn(async () => new Response(incoming))
	);
	const target = document.body.appendChild(document.createElement("div"));
	const component = mount(Appearance, { target });
	onTestFinished(async () => {
		await unmount(component);
		target.remove();
		vi.unstubAllGlobals();
	});
	const apply = page.getByRole("button", { name: "Apply theme", exact: true });
	const more = page.getByRole("button", { name: "More theme actions" });
	const frame = () => target.querySelector("iframe")!.src;
	const request = async () => {
		await more.click();
		await page.getByRole("menuitem", { name: "Allow external resources" }).click();
	};
	const dialog = page.getByRole("dialog", { name: "Allow external resources for this theme?" });
	await expect.element(apply).toBeDisabled();
	await request();
	await dialog.getByRole("button", { name: "Cancel" }).click();
	expect(frame()).not.toContain("external=1");
	await request();
	await dialog.getByRole("button", { name: "Allow" }).click();
	await expect.element(apply).toBeEnabled();
	expect(frame()).toContain("external=1");
	const editor = page.getByRole("textbox", { name: "tangled-theme.css" });
	await editor.click();
	await userEvent.keyboard("{End} ");
	await expect.poll(() => editor.element().textContent).toBe(css + " ");
	incoming = css + " ";
	expect(frame()).toContain("external=1");
	await page.getByRole("button", { name: "Load theme from a string", exact: true }).click();
	const load = page.getByRole("dialog", { name: "Load theme from a string" });
	await load.getByRole("button", { name: "Load theme", exact: true }).click();
	await expect.element(apply).toBeDisabled();
	expect(frame()).not.toContain("external=1");
});
