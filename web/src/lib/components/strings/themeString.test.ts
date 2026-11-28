import { describe, expect, it, vi } from "vitest";
import { MAX_THEME_BYTES } from "#lib/customTheme.ts";
import { isThemeFilename, readThemeString } from "#lib/components/strings/themeString.ts";

const css = "  /* Améthyste */\r\n.dark { color: #906acd; }\r\n";

describe("theme string filenames", () => {
	it.each([
		["tangled-theme.css", true],
		["amethyst.tangled-theme.css", true],
		["not-tangled-theme.css", false],
		["tangled-theme.json", false]
	] as const)("matches %s: %s", (name, expected) => {
		expect(isThemeFilename(name)).toBe(expected);
	});
});

describe("theme string import", () => {
	it.each([
		["alice.example/demo", "alice.example"],
		["/strings/alice.example/demo", "alice.example"],
		["at://alice.example/org.tangled.snippet.string/demo", "alice.example"],
		["at://did:plc:alice/org.tangled.snippet.string/demo", "did%3Aplc%3Aalice"],
		[
			"https://another-instance.example/strings/did%3Aplc%3Aalice/demo/raw?code",
			"did%3Aplc%3Aalice"
		]
	])("reads %s through the local raw route", async (reference, owner) => {
		const read = vi.fn(async () => new Response(css));
		expect(await readThemeString(reference, read)).toBe(css);
		expect(read).toHaveBeenCalledWith(
			`/strings/${owner}/demo/raw`,
			expect.objectContaining({ redirect: "error" })
		);
	});

	it.each([
		"https://untrusted.example/arbitrary.css",
		"//untrusted.example/strings/alice.example/demo",
		"at://alice.example/org.tangled.repo/demo",
		"at://alice.example/org.tangled.snippet.string",
		"at://alice.example/org.tangled.snippet.string/demo#/code",
		"at://alice.example/org.tangled.snippet.string/demo/extra",
		"alice.example/..",
		"alice.example/demo#other",
		"alice.example/a/b",
		"javascript:alert(1)/demo",
		css,
		" ".repeat(4096) + "alice.example/demo"
	])("rejects malformed references without fetching", async (reference) => {
		const read = vi.fn();
		await expect(readThemeString(reference, read)).rejects.toThrow(/enter a string url/i);
		expect(read).not.toHaveBeenCalled();
	});

	it("loads a draft with external references without fetching the references", async () => {
		const css = '@import "https://themes.example/paper.css";';
		const read = vi.fn(async () => new Response(css));
		expect(await readThemeString("alice.example/demo", read)).toBe(css);
		expect(read.mock.calls).toHaveLength(1);
	});

	it("validates downloaded CSS", async () => {
		await expect(
			readThemeString("alice.example/demo", async () => new Response('@import "other.css";'))
		).rejects.toThrow();
	});

	it("caps unadvertised UTF-8 bytes, not characters", async () => {
		const atLimit = "/*" + "é".repeat((MAX_THEME_BYTES - 4) / 2) + "*/";
		const read = (contents: string) =>
			readThemeString("alice.example/demo", async () => new Response(contents));
		expect(await read(atLimit)).toBe(atLimit);
		await expect(read(atLimit + " ")).rejects.toThrow(/over/i);
	});

	it.each([
		[404, /not found/i],
		[502, /could not read/i]
	] as const)("rejects a %i string response", async (status, message) => {
		await expect(
			readThemeString("alice.example/demo", async () => new Response(null, { status }))
		).rejects.toThrow(message);
	});
});
