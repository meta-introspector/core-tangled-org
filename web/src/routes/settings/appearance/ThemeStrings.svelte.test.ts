import { page } from "vitest/browser";
import { afterEach, expect, it, vi } from "vitest";
import { mount, unmount } from "svelte";
import ThemeStrings from "#routes/settings/appearance/ThemeStrings.svelte";

const { getAuth, putTextString, url } = vi.hoisted(() => ({
	getAuth: vi.fn(),
	putTextString: vi.fn(),
	url: new URL("https://tangled.test/settings/appearance")
}));
vi.mock("#lib/auth.svelte.ts", () => ({ getAuth }));
vi.mock("#lib/api/strings.ts", () => ({ putTextString }));
vi.mock("$app/state", () => ({ page: { url } }));

let component: ReturnType<typeof mount>;
let draft: string;
function open(css = ".tngl-button { color: plum; }") {
	draft = css;
	component = mount(ThemeStrings, {
		target: document.body,
		props: {
			get css() {
				return draft;
			},
			onimport: (value: string) => (draft = value)
		}
	});
}
afterEach(async () => {
	await unmount(component);
	url.search = "";
	vi.unstubAllGlobals();
	vi.resetAllMocks();
});

it("does not overwrite a changed draft with a late deep-link import", async () => {
	const read = Promise.withResolvers<Response>();
	vi.stubGlobal(
		"fetch",
		vi.fn().mockReturnValueOnce(read.promise).mockResolvedValueOnce(new Response(".retried {}"))
	);
	url.searchParams.set("string", "alice.test/theme");
	open();
	const load = page.getByRole("dialog", { name: "Load theme from a string" });
	const loadTheme = load.getByRole("button", { name: "Load theme", exact: true });
	await expect.element(loadTheme).toBeDisabled();
	draft = ".edited {}";
	read.resolve(new Response(".imported {}"));
	await expect
		.poll(() => document.querySelector("[role=alert]")?.textContent)
		.toContain("Draft changed");
	expect(draft).toBe(".edited {}");
	await loadTheme.click();
	await expect.poll(() => draft).toBe(".retried {}");
});

it("resumes a draft after login and publishes only its CSS on confirmation", async () => {
	open('@import "https://themes.example/paper.css";');
	const original = draft;
	await page.getByRole("button", { name: "Publish theme" }).click();
	await expect.element(page.getByRole("button", { name: "Copy CSS" })).toBeVisible();
	const login = page.getByRole("link", { name: "Sign in" }).element() as HTMLAnchorElement;
	login.addEventListener("click", (event) => event.preventDefault(), { once: true });
	login.click();
	const target = new URL(login.href).searchParams.get("return_url")!;
	await unmount(component);
	url.search = new URL(target, url).search;
	getAuth.mockReturnValue({
		currentDid: "did:plc:alice",
		agentFor: async () => ({}),
		bobbinUrl: "https://bobbin.test"
	});
	open(".default {}");
	const confirm = page.getByRole("button", { name: "Publish", exact: true });
	await expect.element(confirm).toBeVisible();
	expect(draft).toBe(original);
	expect(putTextString).not.toHaveBeenCalled();
	await confirm.click();
	await expect.element(page.getByRole("button", { name: "Copy link" })).toBeVisible();
	expect(putTextString).toHaveBeenCalledWith(
		expect.anything(),
		expect.anything(),
		expect.any(String),
		{ contents: original, description: "", name: "tangled-theme.css" }
	);
	const rkey = putTextString.mock.calls[0][2];
	await expect
		.element(page.getByRole("link", { name: "View string" }))
		.toHaveAttribute("href", `/strings/did%3Aplc%3Aalice/${rkey}`);
});

it("rejects invalid CSS in a resumed draft", async () => {
	sessionStorage.setItem("tangled.appearance.publish-draft", '@import "remote.css";');
	url.search = "?publish";
	open(".unchanged {}");
	await expect.element(page.getByRole("alert")).toBeVisible();
	expect(draft).toBe(".unchanged {}");
	expect(sessionStorage.getItem("tangled.appearance.publish-draft")).toBeNull();
});

it("stays in the editor when the sign-in stash is unavailable", async () => {
	open();
	await page.getByRole("button", { name: "Publish theme" }).click();
	vi.stubGlobal("sessionStorage", {
		setItem() {
			throw new Error("Storage disabled");
		}
	});
	const login = page.getByRole("link", { name: "Sign in" }).element();
	expect(login.dispatchEvent(new MouseEvent("click", { cancelable: true, bubbles: true }))).toBe(
		false
	);
	await expect.element(page.getByRole("alert")).toBeVisible();
	await expect.element(page.getByRole("button", { name: "Copy CSS" })).toBeVisible();
	await expect.element(page.getByRole("link", { name: "Sign in without draft" })).toBeVisible();
});
